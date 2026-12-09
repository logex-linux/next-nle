/** Jobs rail: export presets, deterministic mock progress, cancel. */
import { Button, EmptyState, Progress, Segmented } from '../design-system/components';
import { getBridge, startExport } from '../state/session';
import { app, useStore } from '../state/store';
import type { Aspect } from '../state/store';

const STATE_LABEL: Record<string, string> = { queued: '排队', running: '运行中', done: '完成', failed: '失败', canceled: '已取消' };

export function JobsPanel() {
  const jobs = useStore(app, (s) => s.jobs);
  const aspect = useStore(app, (s) => s.aspect);

  return (
    <div>
      <div className="list-head">
        <span>导出</span>
      </div>
      <div className="browser-tools">
        <Segmented
          label="导出画幅"
          value={aspect}
          options={[
            { value: '16:9', label: '16:9' },
            { value: '9:16', label: '9:16' },
            { value: '1:1', label: '1:1' },
          ]}
          onChange={(v) => app.set((s) => ({ ...s, aspect: v as Aspect }))}
        />
        <Button variant="primary" icon="export" onClick={() => startExport(aspect)}>
          开始导出
        </Button>
        <div className="insp-note">
          <span>预览、单帧检查与导出共用同一个渲染入口；Mock 后端只模拟进度，产物由 Agent A 的媒体管线写出。</span>
        </div>
      </div>

      <div className="list-head">
        <span>任务 {jobs.length}</span>
      </div>
      {jobs.length === 0 ? (
        <EmptyState icon="cpu" title="没有任务">
          导入素材或开始导出后，任务会在这里报告进度。
        </EmptyState>
      ) : (
        <div className="job-list">
          {jobs.map((job) => (
            <div className="job-row" key={job.id}>
              <div className="job-line">
                <span className="job-label" title={job.label}>
                  {job.label}
                </span>
                <span className={`job-state is-${job.state}`}>{STATE_LABEL[job.state] ?? job.state}</span>
              </div>
              <div className="job-line">
                <span className="job-detail">{job.detail}</span>
                <span className="job-detail tnum">
                  {Math.round(job.progress * 100)}% · {job.done}/{job.total}
                </span>
              </div>
              <Progress value={job.progress} tone={job.state === 'failed' ? 'danger' : job.state === 'done' ? 'success' : 'accent'} label={job.label} />
              {(job.state === 'queued' || job.state === 'running') && (
                <div className="job-line">
                  <span className="job-detail">{job.message ?? '等待媒体管线'}</span>
                  <Button size="sm" variant="ghost" icon="close" onClick={() => getBridge().cancelJob?.(job.id)}>
                    取消
                  </Button>
                </div>
              )}
              {job.state === 'done' && job.message && <span className="job-detail">{job.message}</span>}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
