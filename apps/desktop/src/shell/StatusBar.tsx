/** Bottom status strip: connection truth, revision, selection and project totals. */
import { StatusLamp, type StatusTone } from '../design-system/components';
import { app, useStore } from '../state/store';
import { locateClip } from '../inspector/clip-model';
import { projectDuration, canvasFor } from '../preview/composition';
import { timecode } from '../timeline/geometry';

export function StatusBar() {
  const status = useStore(app, (s) => s.status);
  const project = useStore(app, (s) => s.project);
  const selection = useStore(app, (s) => s.selection);
  const pending = useStore(app, (s) => s.pendingCommands);
  const aspect = useStore(app, (s) => s.aspect);

  let tone: StatusTone = 'idle';
  let label = '未连接';
  if (pending > 0) {
    tone = 'busy';
    label = '同步中';
  } else if (status?.state === 'connected') {
    tone = 'ok';
    label = status.kind === 'mock' ? 'Mock' : '已连接';
  } else if (status?.state === 'connecting' || status?.state === 'syncing') {
    tone = 'busy';
    label = '连接中';
  } else if (status?.state === 'error' || status?.state === 'offline') {
    tone = 'error';
    label = status.message ?? status.state;
  }

  const loc = project && selection ? locateClip(project, selection) : null;
  const clips = project?.tracks.reduce((n, t) => n + t.clips.length, 0) ?? 0;
  const scene = project ? canvasFor(project, aspect) : null;

  return (
    <footer className="statusbar">
      <StatusLamp tone={tone} label={label} />
      {status && (
        <>
          <span className="status-sep" />
          <span>契约 {status.contractVersion ?? '—'}</span>
          <span className="status-sep" />
          <span>r{status.revision ?? project?.revision ?? '—'}</span>
        </>
      )}
      {loc && (
        <>
          <span className="status-sep" />
          <span>
            {loc.track.name} · {loc.clip.name} · {timecode(Number(loc.clip.startMicros), project!.timebase.fps)}
          </span>
        </>
      )}
      <span className="spacer" />
      {scene && (
        <>
          <span>
            {scene.aspectRatio} {scene.width}×{scene.height}
          </span>
          <span className="status-sep" />
        </>
      )}
      {project && (
        <>
          <span>{clips} 片段</span>
          <span className="status-sep" />
          <span className="tnum">{timecode(projectDuration(project), project.timebase.fps)}</span>
          {pending > 0 && (
            <>
              <span className="status-sep" />
              <span>{pending} 条命令在途</span>
            </>
          )}
        </>
      )}
    </footer>
  );
}
