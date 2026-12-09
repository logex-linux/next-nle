/** Media rail: assets/proxies, import, and the anchor/cue marker index. */
import { useMemo, useRef } from 'react';
import { getBridge } from '../state/session';
import { app, notify, playhead, useStore } from '../state/store';
import { Icon, type IconName } from '../design-system/Icon';
import { Button } from '../design-system/components';
import { formatSeconds } from '../inspector/clip-model';

const KIND_ICON: Record<string, IconName> = { footage: 'film', audio: 'audio', image: 'film', font: 'sheet' };
const KIND_ORDER: Record<string, number> = { footage: 0, image: 1, audio: 2, font: 3 };

export function MediaPanel() {
  const project = useStore(app, (s) => s.project);
  const selection = useStore(app, (s) => s.selection);
  const inputRef = useRef<HTMLInputElement>(null);

  const usage = useMemo(() => {
    const map = new Map<string, number>();
    for (const track of project?.tracks ?? []) for (const clip of track.clips) if ('assetId' in clip) map.set(clip.assetId, (map.get(clip.assetId) ?? 0) + 1);
    return map;
  }, [project]);

  if (!project) return null;
  const assets = [...project.assets].sort((a, b) => (KIND_ORDER[a.kind] ?? 9) - (KIND_ORDER[b.kind] ?? 9) || a.relativePath.localeCompare(b.relativePath));
  const markers = [
    ...project.semanticAnchors.map((a) => ({ id: a.id, at: Number(a.startMicros), end: Number(a.endMicros), kind: 'anchor' as const, label: a.label, sub: a.kind })),
    ...project.cueToSfx.map((c) => ({ id: c.id, at: Number(c.atMicros), end: Number(c.atMicros), kind: 'cue' as const, label: c.cueId, sub: 'sfx' })),
  ].sort((a, b) => a.at - b.at);

  const seek = (micros: number, clipId?: string) => {
    playhead.set({ micros: Math.max(0, Math.round(micros)), playing: false });
    if (clipId) app.set((s) => ({ ...s, selection: clipId }));
  };

  const importFiles = async (files: FileList | null) => {
    if (!files?.length || !project) return;
    const bridge = getBridge();
    if (!bridge.importMedia) {
      notify('info', '当前后端未暴露素材导入（M1 Mock 管线可用）');
      return;
    }
    const requests = [...files].map((f) => ({ name: f.name, sizeBytes: f.size, mime: f.type || 'application/octet-stream' }));
    const result = await bridge.importMedia(requests, project.revision);
    if (result.ok) notify('success', `已登记 ${requests.length} 个素材，代理转码已排队`);
  };

  return (
    <div>
      <div className="list-head">
        <span>素材 {assets.length}</span>
        <Button size="sm" variant="ghost" icon="upload" onClick={() => inputRef.current?.click()}>
          导入
        </Button>
        <input
          ref={inputRef}
          type="file"
          multiple
          hidden
          onChange={(e) => {
            void importFiles(e.target.files);
            e.target.value = '';
          }}
        />
      </div>
      <div className="asset-list">
        {assets.map((asset) => {
          const first = project.tracks.flatMap((t) => t.clips).find((c) => 'assetId' in c && c.assetId === asset.id);
          const probe = asset.probe;
          return (
            <button key={asset.id} type="button" className="asset-row" title={asset.relativePath} onClick={() => first && seek(Number(first.startMicros), first.id)}>
              <span className="asset-icon">
                <Icon name={KIND_ICON[asset.kind] ?? 'layers'} size={13} />
              </span>
              <span>
                <span className="asset-name">{asset.relativePath.split('/').pop()}</span>
                <span className="asset-sub">
                  {probe ? `${probe.container} · ${probe.streams.map((s) => (s.kind === 'video' ? `${s.width}×${s.height}` : `${s.sampleRate}Hz`)).join(' · ')}` : asset.relativePath}
                </span>
              </span>
              <span className="asset-count">{usage.get(asset.id) ?? 0}</span>
            </button>
          );
        })}
      </div>

      <div className="list-head">
        <span>锚点与 Cue {markers.length}</span>
      </div>
      <div className="marker-list">
        {markers.map((m) => (
          <button
            key={m.id}
            type="button"
            className={`marker-row ${m.kind}`}
            title={`${m.label} · ${m.sub}`}
            onClick={() => {
              const clip = project.tracks
                .flatMap((t) => t.clips)
                .find((c) => c.type === 'mg' && Number(c.startMicros) <= m.at && m.at < Number(c.startMicros) + Number(c.durationMicros));
              seek(m.at, clip?.id ?? selection ?? undefined);
            }}
          >
            <span className="marker-kind tnum">{formatSeconds(m.at)}</span>
            <span className="marker-pip" />
            <span className="asset-name">
              {m.label} <span className="text-3">· {m.sub}</span>
            </span>
          </button>
        ))}
      </div>
    </div>
  );
}
