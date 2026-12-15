/**
 * 原生验收回执 — the read-only receipt text built from what the native shell
 * and the Program registry actually reported. It carries digests and identities
 * only: the opaque snapshot token is never part of the evidence it is built
 * from, so it cannot reach the DOM.
 */
import { readNativeEnv } from '../shell/native-env';
import type { NativeQcEvidence } from './native-audit';
import type { RevisionEntry } from './revision-log';

export const RECEIPT_LABEL = '原生验收回执';

const yesNo = (v: boolean | null | undefined): string => (v === true ? '是' : v === false ? '否' : '未知');

/** Validated view of what the shell injected before any page script ran. */
export function startupSummary(): string {
  const env = readNativeEnv();
  const project = env.project === null ? '未注入' : env.project.ok ? `${env.project.target.projectRoot} · ${env.project.target.locator ?? '（无 locator）'}` : `被拒绝：${env.project.reason}`;
  const raw = env.titlebarRaw;
  const rawText = raw === null ? '未注入' : raw.ok ? JSON.stringify(raw.text) : `被拒绝：${raw.reason}`;
  return `原生壳层=${env.isNative ? '是' : '否'} · __NLE_PROJECT__=${project} · __NLE_TITLEBAR__=${env.titlebar.style}（高 ${env.titlebar.height}px，左缩进 ${env.titlebar.insetLeft}px） · __NLE_TITLEBAR__ 原始注入=${rawText}`;
}

export function buildReceipt(ev: NativeQcEvidence, revisions: readonly RevisionEntry[] = []): string {
  const last = revisions.length > 0 ? revisions[revisions.length - 1] : null;
  return [
    `${RECEIPT_LABEL}（只读，由原生回执与节目画面登记表生成）`,
    `结论 ${ev.status}${ev.code ? `（${ev.code}）` : ''}`,
    `工程 ${ev.projectId} · r${ev.revision ?? '?'} · 画布 ${ev.canvasId} · 变体 ${ev.variantId ?? 'base'} · 时间 ${ev.timeMicros}µs`,
    `快照 ${ev.snapshotHash || '未取得'}`,
    `节目画布后备字节 SHA-256（getImageData） ${ev.canvasDigest ?? '未证明'} · 与该帧原生像素一致 ${yesNo(ev.canvasMatchesNative)}`,
    `节目画面登记的原生帧哈希 ${ev.registryFrameHash ?? '未登记'}`,
    `原生帧 ${ev.nativeFrameHash || '未渲染'}（渲染于 ${ev.renderedAtMicros || '?'}µs）`,
    `导出解码 decodedHash ${ev.decodedHash ?? '未返回'} · 审计参考 referenceHash ${ev.referenceHash ?? '未返回'}`,
    `审计快照 ${ev.auditSnapshotHash ?? '未返回'} · 审计状态 ${ev.auditStatus ?? '未知'} · 审计定位 ${ev.auditLocator ?? '未返回'}`,
    `主体证据 提交 ${ev.subjectEvidence} · 原生报告 ${ev.subjectEvidenceObserved ?? '未报告'}`,
    `token 摘要 SHA-256 ${ev.tokenDigest || '未取得'} · 回执一致 frame=${yesNo(ev.tokenEchoes.frame)} export=${yesNo(ev.tokenEchoes.export)} audit=${yesNo(ev.tokenEchoes.audit)}`,
    `导出作业 ${ev.jobId || '未提交'} · 终态 ${ev.jobTerminalState || '未到达'} · 来源 ${ev.jobTerminalSource} · job_status 收到 ${ev.jobStatusPolls} 次 · 进度事件 ${ev.progressEvents} 条 · 订阅=${yesNo(ev.progressSubscribed)} · 仅轮询 job_status=${yesNo(ev.pollOnly)}`,
    `导出路径 ${ev.exportLocator || '未提交'}`,
    `启动注入（只读校验） ${startupSummary()}`,
    `修订事件 nle://revision（只读） 收到 ${revisions.length} 条${last ? ` · 最近 r${last.revision} · commandId=${last.commandId ?? 'null'} · reason=${last.reason ?? 'null'}` : ''}`,
  ].join('\n');
}
