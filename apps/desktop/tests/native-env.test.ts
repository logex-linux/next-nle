/** Native shell handshake parsing: window.__NLE_PROJECT__ and window.__NLE_TITLEBAR__. */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { DEFAULT_TRAFFIC_LIGHTS, applyTitlebar, locatorFromPath, parseProjectInjection, parseTitlebar, readNativeEnv, titlebarMetrics } from '../src/shell/native-env';

describe('__NLE_PROJECT__', () => {
  it('accepts the structured injection the shell emits', () => {
    // Exactly what startup::initialization_script serializes: {projectRoot, locator}.
    assert.deepEqual(parseProjectInjection(Object.freeze({ projectRoot: '/Users/me/Library/Application Support/local.next-nle.desktop/projects/default', locator: 'project.json' })), {
      ok: true,
      target: { projectRoot: '/Users/me/Library/Application Support/local.next-nle.desktop/projects/default', locator: 'project.json' },
    });
  });

  it('accepts a bare root string and an object without locator', () => {
    assert.deepEqual(parseProjectInjection('/Volumes/Edit/launch'), { ok: true, target: { projectRoot: '/Volumes/Edit/launch' } });
    assert.deepEqual(parseProjectInjection({ projectRoot: '/a', locator: '' }), { ok: true, target: { projectRoot: '/a' } });
  });

  it('returns null when nothing was injected', () => {
    assert.equal(parseProjectInjection(undefined), null);
    assert.equal(parseProjectInjection(null), null);
  });

  it('rejects relative roots, traversal, absolute or Windows locators and control characters', () => {
    for (const bad of ['relative/root', 'C:\\proj', '/ok\u0000bad', 42, { locator: 'x.json' }]) assert.equal(parseProjectInjection(bad)?.ok, false, String(bad));
    for (const locator of ['../escape.json', '/abs.json', 'a\\b.json', 'a//b.json', 'C:/x.json']) {
      assert.equal(parseProjectInjection({ projectRoot: '/root', locator })?.ok, false, locator);
    }
  });
});

describe('__NLE_TITLEBAR__', () => {
  it("maps 'overlay' to the traffic-light inset for trafficLightPosition {x:14, y:14}", () => {
    const m = parseTitlebar('overlay');
    assert.equal(m.style, 'overlay');
    assert.deepEqual(m.trafficLights, DEFAULT_TRAFFIC_LIGHTS);
    // 14 (x) + 52 (three 12pt buttons, 20pt pitch) + 16 gap.
    assert.equal(m.insetLeft, 82);
    // Bar centreline aligns with the button centre: 2 × (14 + 6) = 40.
    assert.equal(m.height, 40);
  });

  it('honours structured metrics and clamps nonsense', () => {
    const m = parseTitlebar({ style: 'overlay', trafficLights: { x: 20, y: 18 }, height: 52 });
    assert.equal(m.insetLeft, 88);
    assert.equal(m.height, 52);
    const clamped = parseTitlebar({ style: 'overlay', trafficLights: { x: -5, y: 'a' }, height: 900 });
    assert.deepEqual(clamped.trafficLights, DEFAULT_TRAFFIC_LIGHTS);
    assert.equal(clamped.height, titlebarMetrics().height);
  });

  it('falls back to a native titlebar for absent or unknown values', () => {
    for (const raw of [undefined, null, 'native', 'hidden', { style: 'transparent' }]) {
      const m = parseTitlebar(raw);
      assert.equal(m.style, 'native');
      assert.equal(m.insetLeft, 0);
    }
  });

  it('writes the metrics as CSS variables', () => {
    const props = new Map<string, string>();
    const root = { dataset: {} as Record<string, string>, style: { setProperty: (k: string, v: string) => props.set(k, v) } };
    applyTitlebar(root as unknown as HTMLElement, parseTitlebar('overlay'));
    assert.equal(root.dataset.titlebar, 'overlay');
    assert.equal(props.get('--titlebar-inset'), '82px');
    assert.equal(props.get('--topbar-h'), '40px');
  });
});

describe('native environment', () => {
  it('reads both injections and detects the Tauri runtime', () => {
    const env = readNativeEnv({ __TAURI_INTERNALS__: {}, __NLE_PROJECT__: { projectRoot: '/p', locator: 'project.json' }, __NLE_TITLEBAR__: 'overlay' });
    assert.equal(env.isNative, true);
    assert.deepEqual(env.project, { ok: true, target: { projectRoot: '/p', locator: 'project.json' } });
    assert.equal(env.titlebar.style, 'overlay');
    assert.equal(readNativeEnv({}).isNative, false);
  });

  it('converts dropped Finder paths into project-relative locators only inside the root', () => {
    assert.deepEqual(locatorFromPath('/Users/me/launch/', '/Users/me/launch/media/a.mov'), { ok: true, locator: 'media/a.mov' });
    assert.equal(locatorFromPath('/Users/me/launch', '/Users/me/launch-old/a.mov').ok, false);
    assert.equal(locatorFromPath('/Users/me/launch', '/Users/me/Desktop/a.mov').ok, false);
  });
});
