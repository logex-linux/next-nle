/** Jobs rail: export profile/format, backend-reported progress phases, structured failures and output receipts. */
import { useEffect } from 'react';
import type { ExportProfile } from '../bridge/types';
import { Button, EmptyState, Progress, Segmented } from '../design-system/components';
import { getBridge, refreshJobs, startExport } from '../state/session';
import { app, useStore } from '../state/store';
import type { Aspect } from '../state/store';

const STATE_LABEL: Record<string, string> = { queued: '排队', running: '运行中', done: '完成', failed: '失败', canceled: '已取消' };

const PROFILES: Array<{ value: ExportProfile; label: string; title: string }> = [
  { value: 'ffv1', label: 'FFV1', title: '母版：MKV 无损 RGBA（与预览逐帧一致）' },
  { value: 'h264', label: 'H.264', title: '交付：MP4，合成到不透明黑底' },
  { value: 'hevc', label: 'HEVC', title: '交付：MP4，合成到不透明黑底' },
];

export function JobsPanel() {
  const jobs = useStore(app, (s) => s.jobs);
  const aspect = useStore(app, (s) => s.aspect);
  const profile = useStore(app, (s) => s.exportProfile);
  const status = useStore(app, (s) => s.status);
  const active = jobs.some((j) => j.state === 'queued' || j.state === 'running');

  // Native progress is event-driven; poll job_status as a safety net while anything is active.
  useEffect(() => {
    if (!active || status?.kind !== 'tauri') return;
    const timer = setInterval(() => void refreshJobs(), 2000);
    return () => clearInterval(timer);
  }, [active, status?.kind]);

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
        <Segmented<ExportProfile> label="导出格式" value={profile} options={PROFILES} onChange={(v) => app.set((s) => ({ ...s, exportProfile: v }))} />
        <Button variant="primary" icon="export" disabled={!status?.capabilities.jobs} onClick={() => void startExport(aspect, profile)}>
          开始导出
        </Button>
        <div className="insp-note">
          <span>
            预览、单帧检查与导出共用同一个渲染入口。时长上限由后端决定，超出时会原样显示后端返回的错误码。
            {status?.kind === 'mock' ? ' 当前为 Mock：只模拟进度，不写出文件。' : ''}
          </span>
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
            <div className={`job-row is-${job.state}`} key={job.id} data-job-state={job.state}>
              <div className="job-line">
                <span className="job-label" title={job.label}>
                  {job.label}
                </span>
                <span className={`job-state is-${job.state}`}>{STATE_LABEL[job.state] ?? job.state}</span>
              </div>
              <div className="job-line">
                <span className="job-detail" title={job.detail}>
                  {job.detail}
                </span>
                <span className="job-detail tnum">
                  {Math.round(job.progress * 100)}%{job.total ? ` · ${job.done}/${job.total}` : ''}
                </span>
              </div>
              <Progress value={job.progress} tone={job.state === 'failed' ? 'danger' : job.state === 'done' ? 'success' : 'accent'} label={job.label} />
              {job.error ? (
                <div className="job-error" role="alert">
                  <span className="mono">{job.error.code}</span>
                  <span>{job.error.message}</span>
                </div>
              ) : (
                (job.state === 'queued' || job.state === 'running') && (
                  <div className="job-line">
                    <span className="job-detail">{job.message ?? '等待媒体管线'}</span>
                    {job.cancelable !== false && getBridge().cancelJob ? (
                      <Button size="sm" variant="ghost" icon="close" onClick={() => getBridge().cancelJob?.(job.id)}>
                        取消
                      </Button>
                    ) : (
                      <span className="job-detail text-3">后端不支持取消</span>
                    )}
                  </div>
                )
              )}
              {job.state === 'done' && (
                <span className="job-detail mono" title={job.result?.contentHash}>
                  {job.result?.relativePath ?? job.message}
                  {job.result?.frameCount ? ` · ${job.result.frameCount} 帧` : ''}
                </span>
              )}
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
