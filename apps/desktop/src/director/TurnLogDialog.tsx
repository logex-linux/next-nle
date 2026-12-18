/**
 * Director turn log dialog — the raw evidence behind one turn.
 *
 * Shows the turn's metadata (prompt / assistant text / status / error), the
 * streamed event trail and the full proposal JSON. Inline keyframe `dataUrl`s
 * are elided so the dialog stays readable; everything else is shown verbatim.
 *
 * Read-only drawing: no bridge, no clock, no random source. Esc, the backdrop
 * and `关闭` all end the dialog.
 */
import { useEffect, useRef, type CSSProperties } from 'react'
import { Button } from '../design-system/components'
import type { DirectorProposal, DirectorTurn, DirectorTurnStatus } from './types'

const STATUS_LABEL: Record<DirectorTurnStatus, string> = {
  streaming: '生成中',
  proposal_ready: '阶段 1 · 待批准',
  applied: '阶段 2 · 已应用',
  rejected: '已驳回',
  undone: '已撤销',
  aborted: '已中止',
  error: '出错',
}

const BACKDROP: CSSProperties = {
  position: 'fixed', inset: 0, zIndex: 70, display: 'grid', placeItems: 'center',
  padding: 24, background: 'rgba(0, 0, 0, 0.72)',
}
const DIALOG: CSSProperties = {
  display: 'grid', gridTemplateRows: 'auto minmax(0, 1fr)', gap: 10, width: 'min(880px, 92vw)',
  maxHeight: '84vh', padding: 12, background: 'var(--surface-2)', border: '1px solid var(--line-strong)',
  borderRadius: 10, boxShadow: 'var(--shadow-popover)', cursor: 'default',
}
const HEAD: CSSProperties = { display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 12 }
const HEAD_TITLE: CSSProperties = { display: 'flex', alignItems: 'baseline', gap: 8, flexWrap: 'wrap', minWidth: 0 }
const BODY: CSSProperties = { display: 'grid', gap: 12, alignContent: 'start', overflow: 'auto', minHeight: 0 }
const SECTION: CSSProperties = { display: 'grid', gap: 6 }
const META: CSSProperties = {
  display: 'grid', gap: 6, padding: '6px 8px', border: '1px solid var(--line)', borderRadius: 8, background: 'var(--surface-1)',
}
const META_ROW: CSSProperties = { display: 'flex', alignItems: 'baseline', gap: 8, flexWrap: 'wrap' }
const PROSE: CSSProperties = { margin: 0, whiteSpace: 'pre-wrap', wordBreak: 'break-word' }
const PRE: CSSProperties = {
  margin: 0, padding: '6px 8px', maxHeight: 220, overflow: 'auto', whiteSpace: 'pre-wrap', wordBreak: 'break-word',
  fontSize: 'var(--fs-micro)', lineHeight: 'var(--lh-micro)', background: 'var(--surface-0)',
  border: '1px solid var(--line)', borderRadius: 6, color: 'var(--text-2)',
}
const EVENT_LIST: CSSProperties = { display: 'grid', gap: 6, margin: 0, padding: 0, listStyle: 'none' }
const EVENT: CSSProperties = {
  display: 'grid', gap: 4, padding: '6px 8px', border: '1px solid var(--line)', borderRadius: 8, background: 'var(--surface-1)',
}
const EVENT_HEAD: CSSProperties = { display: 'flex', alignItems: 'baseline', gap: 8, flexWrap: 'wrap' }
const ALERT: CSSProperties = {
  display: 'flex', alignItems: 'flex-start', gap: 6, padding: '6px 8px', borderRadius: 8, color: 'var(--text-1)',
  border: '1px solid color-mix(in srgb, var(--danger) 55%, var(--line))',
  background: 'color-mix(in srgb, var(--danger) 12%, transparent)',
}

/** Pretty JSON that never throws on `undefined` or a circular payload. */
function pretty(value: unknown): string {
  if (value === undefined) return '—'
  try {
    return JSON.stringify(value, null, 2) ?? '—'
  } catch {
    return String(value)
  }
}

/** The proposal as logged: keyframe dataUrls are replaced by a length note. */
function proposalLog(proposal: DirectorProposal): unknown {
  return {
    ...proposal,
    previews: (proposal.previews ?? []).map((preview) => ({
      timeMicros: preview.timeMicros,
      path: preview.path,
      ...(preview.dataUrl ? { dataUrl: `（已省略 ${preview.dataUrl.length} 字符内联预览）` } : {}),
    })),
  }
}

export interface TurnLogDialogProps {
  turn: DirectorTurn
  onClose: () => void
}

export function TurnLogDialog({ turn, onClose }: TurnLogDialogProps) {
  const dialogRef = useRef<HTMLDivElement | null>(null)

  useEffect(() => {
    dialogRef.current?.focus()
  }, [turn.turnId])

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      event.preventDefault()
      onClose()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [onClose])

  const events = turn.events ?? []
  const hasRevisions = turn.turnStartRevision !== undefined || turn.turnEndRevision !== undefined

  return (
    <div style={BACKDROP} role="presentation" onClick={onClose}>
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label={`回合日志 ${turn.turnId}`}
        tabIndex={-1}
        style={DIALOG}
        onClick={(event) => event.stopPropagation()}
      >
        <header style={HEAD}>
          <div style={HEAD_TITLE}>
            <strong>回合日志</strong>
            <span className="mono text-3">{turn.turnId}</span>
            <span className="text-3">{STATUS_LABEL[turn.status] ?? turn.status}</span>
          </div>
          <Button variant="ghost" size="sm" icon="close" onClick={onClose}>关闭（Esc）</Button>
        </header>

        <div style={BODY}>
          <section style={SECTION}>
            <div style={META}>
              <div style={META_ROW}>
                <span className="text-3">提示词</span>
                <p style={PROSE}>{turn.userPrompt || '（空）'}</p>
              </div>
              {turn.assistantText ? (
                <div style={META_ROW}>
                  <span className="text-3">助手文本</span>
                  <p style={PROSE}>{turn.assistantText}</p>
                </div>
              ) : null}
              <div style={META_ROW}>
                {hasRevisions ? (
                  <span className="tnum text-3">
                    r{turn.turnStartRevision ?? '—'} → r{turn.turnEndRevision ?? '—'}
                  </span>
                ) : null}
                {turn.sessionExpired ? <span className="text-3">会话已过期</span> : null}
                {turn.changeSummary ? (
                  <span className="tnum text-3">
                    修改 {turn.changeSummary.modifiedClips.length} · 新增 {turn.changeSummary.addedClips.length} · 移除{' '}
                    {turn.changeSummary.removedClips.length} · 画布 {turn.changeSummary.canvases.length} · 保留覆盖{' '}
                    {turn.changeSummary.preservedOverrides}
                  </span>
                ) : null}
                <span className="tnum text-3">{events.length} 条事件</span>
              </div>
            </div>
          </section>

          {turn.error ? (
            <div role="alert" style={ALERT}>
              <span>
                <strong>{turn.error.code}</strong>：{turn.error.message}
              </span>
            </div>
          ) : null}

          <section style={SECTION}>
            <span className="text-3">事件（{events.length}）</span>
            {events.length > 0 ? (
              <ol style={EVENT_LIST}>
                {events.map((event, index) => (
                  <li key={`${event.ts}:${event.kind}:${index}`} style={EVENT}>
                    <div style={EVENT_HEAD}>
                      <span className="tnum text-3">{event.ts}</span>
                      <span className="mono">{event.kind}</span>
                    </div>
                    <pre className="mono" style={PRE}>{pretty(event.payload)}</pre>
                  </li>
                ))}
              </ol>
            ) : (
              <span className="text-3">本轮没有记录到事件</span>
            )}
          </section>

          <section style={SECTION}>
            <span className="text-3">提案 JSON</span>
            {turn.proposal ? (
              <pre className="mono" style={PRE}>{pretty(proposalLog(turn.proposal))}</pre>
            ) : (
              <span className="text-3">本轮没有提案</span>
            )}
          </section>
        </div>
      </div>
    </div>
  )
}
