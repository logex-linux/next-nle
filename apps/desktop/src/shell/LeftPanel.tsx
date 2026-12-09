/** Left rail: shot library, media index and jobs behind one dense tab strip. */
import { LIBRARY_SHOTS } from '@next-nle/shot-library';
import { Tabs } from '../design-system/components';
import { useStore } from '../state/store';
import { app, type LeftTab } from '../state/store';
import { JobsPanel } from './JobsPanel';
import { MediaPanel } from './MediaPanel';
import { ShotBrowser } from './ShotBrowser';

export function LeftPanel() {
  const tab = useStore(app, (s) => s.leftTab);
  const project = useStore(app, (s) => s.project);
  const jobs = useStore(app, (s) => s.jobs);
  const active = jobs.filter((j) => j.state === 'queued' || j.state === 'running').length;

  return (
    <aside className="leftpanel" aria-label="媒体与镜头库">
      <Tabs<LeftTab>
        value={tab}
        tabs={[
          { value: 'shots', label: '镜头库', count: LIBRARY_SHOTS.length },
          { value: 'media', label: '媒体', count: project?.assets.length },
          { value: 'jobs', label: '任务', count: active || undefined },
        ]}
        onChange={(v) => app.set((s) => ({ ...s, leftTab: v }))}
      />
      <div className="panel-body">{tab === 'shots' ? <ShotBrowser /> : tab === 'media' ? <MediaPanel /> : <JobsPanel />}</div>
      <div className="panel-foot">
        <span className="text-3">
          {tab === 'shots' && '点击镜头插入播放头 · 自动接力上一镜头的 handoffOut'}
          {tab === 'media' && '素材仅保存项目相对路径 · 代理由媒体管线生成'}
          {tab === 'jobs' && '任务进度每 150 ms 推进一次（Mock）'}
        </span>
      </div>
    </aside>
  );
}
