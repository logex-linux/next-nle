use crate::{backend::ManagedBackend, startup};
use serde_json::{json, Value};
use std::ffi::OsString;

struct Scratch(std::path::PathBuf);
impl Scratch {
    fn new() -> Self {
        static ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let p = std::env::temp_dir().join(format!(
            "nle-shell-{}-{}",
            std::process::id(),
            ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).unwrap();
    }
}

#[test]
fn concurrent_default_project_publication_never_replaces_a_winner() {
    let scratch = Scratch::new();
    let output = scratch.0.join("project.json");
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(16));
    let workers: Vec<_> = (0..16)
        .map(|i| {
            let output = output.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                startup::publish_new(&output, format!("writer{i}").as_bytes()).unwrap()
            })
        })
        .collect();
    let wins = workers
        .into_iter()
        .map(|worker| worker.join().unwrap() as usize)
        .sum::<usize>();
    assert_eq!(wins, 1);
    let winner = std::fs::read(&output).unwrap();
    assert!(!startup::publish_new(&output, b"must not overwrite user data").unwrap());
    assert_eq!(std::fs::read(&output).unwrap(), winner);
    assert_eq!(std::fs::read_dir(&scratch.0).unwrap().count(), 1);
}

#[test]
fn publication_retries_staging_collision_without_removing_the_existing_file() {
    let scratch = Scratch::new();
    let collision = scratch.0.join(".tmp-stale");
    let fresh = scratch.0.join(".tmp-fresh");
    let output = scratch.0.join("project.json");
    std::fs::write(&collision, b"stale staging data").unwrap();
    let mut candidates = [collision.clone(), fresh.clone()].into_iter();
    assert!(
        startup::publish_with_temporary(&output, b"new project", || Ok(candidates.next().unwrap()))
            .unwrap()
    );
    assert_eq!(std::fs::read(collision).unwrap(), b"stale staging data");
    assert_eq!(std::fs::read(output).unwrap(), b"new project");
    assert!(!fresh.exists());
}

#[test]
fn startup_script_escapes_json_without_requiring_node() {
    let scratch = Scratch::new();
    let root = scratch.0.join("工程'\"</script>\u{2028}\u{2029}");
    let target = startup::resolve(
        [OsString::from("--project-root"), root.into_os_string()],
        |_| None,
        &scratch.0,
    )
    .unwrap();
    let script = startup::initialization_script(&target, None).unwrap();
    assert!(!script.contains('<') && !script.contains('\u{2028}') && !script.contains('\u{2029}'));
    let (_, tail) = script.split_once("Object.freeze(").unwrap();
    let (payload, _) = tail.split_once(")}").unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(payload).unwrap(),
        serde_json::to_value(target).unwrap()
    );
}

#[test]
fn startup_cli_overrides_env_and_default_targets_are_persistent_real_projects() {
    let s = Scratch::new();
    let default = startup::resolve([], |_| None, &s.0).unwrap();
    assert_eq!(
        default.project_root,
        s.0.join("projects/default")
            .canonicalize()
            .unwrap()
            .to_str()
            .unwrap()
    );
    let backend = ManagedBackend::default();
    startup::bootstrap(&default, &backend, None).unwrap();
    let file = std::path::Path::new(&default.project_root).join("project.json");
    let hash = nle_media::hash_file(&file).unwrap();
    assert_eq!(
        backend
            .session()
            .unwrap()
            .service
            .project_snapshot(None)
            .unwrap()["schemaVersion"],
        // New native projects consume the maximum supported contract surface; the
        // reopened project below proves an existing file is never rewritten.
        "1.2.0"
    );
    let reopened = ManagedBackend::default();
    startup::bootstrap(&default, &reopened, None).unwrap();
    assert_eq!(nle_media::hash_file(&file).unwrap(), hash);
    let root = s.0.join("中文 CLI");
    std::fs::create_dir(&root).unwrap();
    std::fs::copy(&file, root.join("工程.json")).unwrap();
    let cli = startup::resolve(
        [
            OsString::from("--project-root"),
            root.clone().into_os_string(),
            OsString::from("--project-locator=工程.json"),
        ],
        |_| Some(OsString::from("ignored")),
        &s.0,
    )
    .unwrap();
    assert_eq!(
        cli.project_root,
        root.canonicalize().unwrap().to_str().unwrap()
    );
    assert_eq!(cli.locator, "工程.json");
    startup::bootstrap(&cli, &ManagedBackend::default(), None).unwrap();
    let env_root = s.0.join("环境变量工程");
    let env = startup::resolve(
        [],
        |key| {
            if key == "NLE_PROJECT_ROOT" {
                Some(env_root.clone().into_os_string())
            } else {
                None
            }
        },
        &s.0,
    )
    .unwrap();
    assert_eq!(
        env.project_root,
        env_root.canonicalize().unwrap().to_str().unwrap()
    );
}

#[test]
fn startup_rejects_ambiguous_non_utf8_and_escaping_targets() {
    use std::os::unix::ffi::OsStringExt;
    let s = Scratch::new();
    for args in [
        vec!["--unknown"],
        vec!["--project-root"],
        vec!["--project-root="],
        vec!["--project-root=a", "--project-root=b"],
    ] {
        assert!(startup::resolve(args.into_iter().map(OsString::from), |_| None, &s.0).is_err());
    }
    assert!(startup::resolve([], |_| Some(OsString::from_vec(vec![255])), &s.0).is_err());
    assert!(startup::resolve(
        [OsString::from("--project-locator=../outside.json")],
        |_| None,
        &s.0
    )
    .is_err());
    assert!(startup::resolve(
        [OsString::from("--project-locator=/absolute.json")],
        |_| None,
        &s.0
    )
    .is_err());
}

#[test]
fn invalid_or_missing_explicit_targets_do_not_create_directories() {
    let scratch = Scratch::new();
    let missing_root = scratch.0.join("missing");
    for locator in ["../escaped.json", "nested/missing.json"] {
        assert!(startup::resolve(
            [
                OsString::from("--project-root"),
                missing_root.clone().into_os_string(),
                OsString::from(format!("--project-locator={locator}")),
            ],
            |_| None,
            &scratch.0,
        )
        .is_err());
        assert!(!missing_root.exists());
    }
    let outside = Scratch::new();
    let target = outside.0.join("p.json");
    std::fs::write(&target, b"outside").unwrap();
    std::os::unix::fs::symlink(&outside.0, scratch.0.join("link")).unwrap();
    assert!(startup::resolve(
        [
            OsString::from("--project-root"),
            scratch.0.clone().into_os_string(),
            OsString::from("--project-locator=link/p.json"),
        ],
        |_| None,
        &scratch.0,
    )
    .is_err());
    assert_eq!(std::fs::read(target).unwrap(), b"outside");
}

#[test]
fn startup_does_not_overwrite_invalid_existing_project() {
    let s = Scratch::new();
    let target = startup::resolve([], |_| None, &s.0).unwrap();
    let file = std::path::Path::new(&target.project_root).join(&target.locator);
    std::fs::write(&file, b"user file, not a project").unwrap();
    assert!(startup::bootstrap(&target, &ManagedBackend::default(), None).is_err());
    assert_eq!(std::fs::read(&file).unwrap(), b"user file, not a project");
}

#[test]
fn main_window_waits_for_startup_script_and_uses_approved_overlay() {
    let config: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
    let window = &config["app"]["windows"][0];
    assert_eq!(
        window["create"], false,
        "setup must inject before window creation"
    );
    assert_eq!(window["titleBarStyle"], "Overlay");
    assert_eq!(window["hiddenTitle"], true);
    assert_eq!(window["decorations"], true);
    assert_eq!(window["trafficLightPosition"], json!({"x":14,"y":14}));
    assert_eq!(window["width"], 1440);
    assert_eq!(window["height"], 900);
}

#[cfg(feature = "external-tools")]
#[test]
fn initialization_script_is_safe_javascript_and_does_not_leak_to_other_origins() {
    let s = Scratch::new();
    let root = s.0.join("工程'\"<script>\u{2028}");
    let target = startup::resolve(
        [OsString::from("--project-root"), root.into_os_string()],
        |_| None,
        &s.0,
    )
    .unwrap();
    let script = startup::initialization_script(&target, Some("http://localhost:1420")).unwrap();
    assert!(script.contains("\\u003c"));
    assert!(script.contains("\\u2028"));
    let packaged = startup::initialization_script(&target, None).unwrap();
    let code = r#"
      const vm = require('vm'), assert = require('assert/strict');
      const [dev, packaged, expected] = JSON.parse(process.argv[1]);
      function verify(script, url, trusted) {
        const window = {};
        vm.runInNewContext(script, {window, location: new URL(url)});
        if (trusted) {
          assert.equal(JSON.stringify(window.__NLE_PROJECT__), JSON.stringify(expected));
          assert.equal(window.__NLE_TITLEBAR__, 'overlay');
          assert(Object.isFrozen(window.__NLE_PROJECT__));
          assert(!Object.getOwnPropertyDescriptor(window, '__NLE_TITLEBAR__').writable);
        } else {
          assert.equal(window.__NLE_PROJECT__, undefined);
          assert.equal(window.__NLE_TITLEBAR__, undefined);
        }
      }
      verify(dev, 'http://localhost:1420/', true);
      verify(dev, 'http://localhost:1421/', false);
      verify(dev, 'tauri://localhost/', false);
      verify(packaged, 'tauri://localhost/', true);
      verify(packaged, 'tauri://localhost:1234/', false);
      verify(packaged, 'tauri://evil.example/', false);
      verify(packaged, 'https://localhost/', false);
    "#;
    let input = serde_json::to_string(&(script, packaged, target)).unwrap();
    let output = std::process::Command::new("node")
        .args(["-e", code, &input])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}
