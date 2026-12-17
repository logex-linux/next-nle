// Adapted from OpenFilm (MIT License, Copyright (c) 2026 OpenFilm contributors); see THIRD_PARTY_NOTICES.md.
/**
 * Director turn proposal card — the two-stage physical gate as UI.
 *
 * Derived from OpenFilm's `AttachmentPreview.tsx` (inline preview thumbnails that open a
 * lightbox, closed with Esc) and `AgentPermissionCard.tsx` (an explicit approve / reject
 * gate that is only offered while a proposal is pending). Stage 1 shows the beat sheet
 * and the ephemeral keyframe previews; Stage 2 is `批准并应用`. An applied turn shows
 * `turnStartRevision → turnEndRevision`, its change summary and one atomic
 * `撤销本轮改动`, which fails closed with `DIRECTOR_TURN_UNDO_CONFLICT` on a subsequent
 * manual edit.
 *
 * Drawing and local lightbox state only: no bridge, no clock, no random source.
 */
import { useEffect, useState, type CSSProperties } from 'react'
import { Button } from '../design-system/components'
import { Icon } from '../design-system/Icon'
import { formatMicros } from './prompt-text'
import type { DirectorBeat, DirectorTurn, DirectorTurnStatus, TurnChangeSummary } from './types'

const CARD: CSSProperties = {
  display: 'grid', gap: 10, padding: 10, border: '1px solid var(--line)', borderRadius: 10, background: 'var(--surface-1)',
}
const HEAD: CSSProperties = { display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 8 }
const SECTION: CSSProperties = { display: 'grid', gap: 6 }
const BEAT_LIST: CSSProperties = { display: 'grid', gap: 6, margin: 0, padding: 0, listStyle: 'none' }
const BEAT: CSSProperties = {
  display: 'grid', gap: 2, padding: '6px 8px', border: '1px solid var(--line)', borderRadius: 8, background: 'var(--surface-2)',
}
const BEAT_HEAD: CSSProperties = { display: 'flex', alignItems: 'baseline', gap: 8, flexWrap: 'wrap' }
const THUMB_ROW: CSSProperties = { display: 'flex', flexWrap: 'wrap', gap: 6 }
const THUMB: CSSProperties = {
  position: 'relative', display: 'block', width: 96, height: 54, padding: 0, overflow: 'hidden', cursor: 'zoom-in',
  border: '1px solid var(--line)', borderRadius: 6, background: 'var(--viewer-well)', color: 'var(--text-3)',
}
const THUMB_IMG: CSSProperties = { width: '100%', height: '100%', objectFit: 'cover', display: 'block' }
const THUMB_FALLBACK: CSSProperties = { display: 'grid', placeItems: 'center', height: '100%' }
const THUMB_TIME: CSSProperties = {
  position: 'absolute', right: 2, bottom: 2, padding: '0 3px', borderRadius: 4, fontSize: 10,
  background: 'rgba(0, 0, 0, 0.62)', color: '#fff',
}
const BACKDROP: CSSProperties = {
  position: 'fixed', inset: 0, zIndex: 60, display: 'grid', placeItems: 'center', cursor: 'zoom-out',
  padding: 24, background: 'rgba(0, 0, 0, 0.72)',
}
const LIGHTBOX: CSSProperties = {
  display: 'grid', gap: 8, padding: 10, maxWidth: '88vw', cursor: 'default', background: 'var(--surface-2)',
  border: '1px solid var(--line-strong)', borderRadius: 10, boxShadow: 'var(--shadow-popover)',
}
const LIGHTBOX_IMG: CSSProperties = {
  display: 'block', maxWidth: '80vw', maxHeight: '70vh', borderRadius: 6, background: 'var(--viewer-well)',
}
const LIGHTBOX_FOOT: CSSProperties = { display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 12 }
const ACTIONS: CSSProperties = { display: 'flex', alignItems: 'center', gap: 6, flexWrap: 'wrap' }
const ALERT: CSSProperties = {
  display: 'flex', alignItems: 'flex-start', gap: 6, padding: '6px 8px', borderRadius: 8, color: 'var(--text-1)',
  border: '1px solid color-mix(in srgb, var(--danger) 55%, var(--line))',
  background: 'color-mix(in srgb, var(--danger) 12%, transparent)',
}
const CHIPS: CSSProperties = { display: 'flex', flexWrap: 'wrap', gap: 4 }
const CHIP: CSSProperties = {
  padding: '1px 6px', border: '1px solid var(--line)', borderRadius: 999, fontSize: 'var(--fs-ui)',
  background: 'var(--surface-2)', color: 'var(--text-2)',
}

/** Physical undo conflict: the project moved past this turn's end revision. */
export const UNDO_CONFLICT_CODE = 'DIRECTOR_TURN_UNDO_CONFLICT'

const STATUS_LABEL: Record<DirectorTurnStatus, string> = {
  streaming: '生成中',
  proposal_ready: '阶段 1 · 待批准',
  applied: '阶段 2 · 已应用',
  rejected: '已驳回',
  undone: '已撤销',
  aborted: '已中止',
  error: '出错',
}

function BeatRow({ beat }: { beat: DirectorBeat }) {
  return (
    <li style={BEAT}>
      <div style={BEAT_HEAD}>
        <span className="tnum text-3">
          {formatMicros(beat.timeMicros)} → {formatMicros(beat.endMicros)}
        </span>
        {beat.label ? <span>{beat.label}</span> : null}
      </div>
      {beat.spokenCue ? <p style={{ margin: 0 }}>{beat.spokenCue}</p> : null}
      {beat.visualAction ? <p className="text-3" style={{ margin: 0 }}>{beat.visualAction}</p> : null}
    </li>
  )
}

function SummaryChips({ summary }: { summary: TurnChangeSummary }) {
  const groups: Array<[string, string[]]> = [
    ['修改', summary.modifiedClips],
    ['新增', summary.addedClips],
    ['移除', summary.removedClips],
    ['画布', summary.canvases],
  ]
  return (
    <div style={CHIPS}>
      {groups.flatMap(([label, ids]) =>
        ids.map((id) => <span key={`${label}:${id}`} style={CHIP}>{label} · {id}</span>),
      )}
      {summary.preservedOverrides > 0 ? <span style={CHIP}>保留覆盖 {summary.preservedOverrides}</span> : null}
    </div>
  )
}

export interface TurnProposalCardProps {
  turn: DirectorTurn
  onApprove: (turnId: string) => void
  onReject: (turnId: string) => void
  onUndo: (turnId: string) => void
  onOpenLog: (turn: DirectorTurn) => void
}

export function TurnProposalCard({ turn, onApprove, onReject, onUndo, onOpenLog }: TurnProposalCardProps) {
  const [openAt, setOpenAt] = useState<number | null>(null)
  const beats = turn.proposal?.beats ?? []
  const previews = turn.proposal?.previews ?? []
  const lightbox = openAt === null ? null : previews[openAt] ?? null
  const lightboxOpen = lightbox !== null

  // Another turn reuses the card, so the lightbox never survives the switch.
  useEffect(() => setOpenAt(null), [turn.turnId])

  useEffect(() => {
    if (!lightboxOpen) return
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      event.preventDefault()
      setOpenAt(null)
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [lightboxOpen])

  const undoDisabled = turn.sessionExpired === true || turn.status === 'undone'
  const undoTitle = turn.sessionExpired
    ? '会话已过期，本轮改动不可撤销'
    : turn.status === 'undone'
      ? '本轮改动已撤销'
      : '仅当工程仍停在回合结束 revision 时可撤销'
  const showUndo = turn.turnStartRevision !== undefined || turn.turnEndRevision !== undefined || Boolean(turn.changeSummary)
  const conflict = turn.error?.code === UNDO_CONFLICT_CODE

  return (
    <article className="turn-proposal-card" style={CARD} aria-label={`导演回合 ${turn.turnId}`}>
      <header style={HEAD}>
        <span className="text-3">{STATUS_LABEL[turn.status] ?? turn.status}</span>
        <Button variant="ghost" size="sm" icon="sheet" onClick={() => onOpenLog(turn)} title="查看本轮事件日志">
          日志
        </Button>
      </header>

      {beats.length > 0 ? (
        <section style={SECTION}>
          <span className="text-3">阶段 1 · Beat Sheet</span>
          <ol style={BEAT_LIST}>
            {beats.map((beat, index) => (
              <BeatRow key={`${beat.timeMicros}:${index}`} beat={beat} />
            ))}
          </ol>
        </section>
      ) : null}

      {previews.length > 0 ? (
        <section style={SECTION}>
          <span className="text-3">关键帧预览（点击放大）</span>
          <div style={THUMB_ROW}>
            {previews.map((preview, index) => (
              <button
                key={`${preview.timeMicros}:${preview.path}`}
                type="button"
                style={THUMB}
                title={`${formatMicros(preview.timeMicros)} · ${preview.path}`}
                aria-label={`放大关键帧预览 ${formatMicros(preview.timeMicros)}`}
                onClick={() => setOpenAt(index)}
              >
                {preview.dataUrl ? (
                  <img src={preview.dataUrl} alt="" style={THUMB_IMG} />
                ) : (
                  <span style={THUMB_FALLBACK}><Icon name="film" size={16} /></span>
                )}
                <span className="tnum" style={THUMB_TIME}>{formatMicros(preview.timeMicros)}</span>
              </button>
            ))}
          </div>
        </section>
      ) : null}

      {turn.status === 'proposal_ready' && turn.proposal ? (
        <div style={ACTIONS}>
          <Button variant="primary" icon="check" onClick={() => onApprove(turn.turnId)}>批准并应用</Button>
          <Button variant="secondary" icon="close" onClick={() => onReject(turn.turnId)}>驳回</Button>
        </div>
      ) : null}

      {showUndo ? (
        <section style={SECTION}>
          <div style={ACTIONS}>
            {turn.turnStartRevision !== undefined && turn.turnEndRevision !== undefined ? (
              <span className="tnum text-3" style={{ flex: '1 1 auto' }}>
                revision {turn.turnStartRevision} → {turn.turnEndRevision}
              </span>
            ) : null}
            <Button variant="secondary" icon="undo" disabled={undoDisabled} title={undoTitle} onClick={() => onUndo(turn.turnId)}>
              撤销本轮改动
            </Button>
          </div>
          {turn.changeSummary ? <SummaryChips summary={turn.changeSummary} /> : null}
        </section>
      ) : null}

      {conflict ? (
        <div role="alert" style={ALERT}>
          <Icon name="warning" size={14} style={{ flex: 'none', color: 'var(--danger)' }} />
          <span>
            <strong>撤销冲突（{UNDO_CONFLICT_CODE}）</strong>：本轮改动之后工程已有新的编辑，本轮撤销已失效。
            {turn.error?.message ? ` ${turn.error.message}` : ''}
          </span>
        </div>
      ) : null}

      {lightbox ? (
        <div style={BACKDROP} role="presentation" onClick={() => setOpenAt(null)}>
          <div
            role="dialog"
            aria-modal="true"
            aria-label={`关键帧预览 ${formatMicros(lightbox.timeMicros)}`}
            style={LIGHTBOX}
            onClick={(event) => event.stopPropagation()}
          >
            {lightbox.dataUrl ? (
              <img src={lightbox.dataUrl} alt={`关键帧 ${formatMicros(lightbox.timeMicros)}`} style={LIGHTBOX_IMG} />
            ) : (
              <div className="text-3" style={{ padding: 24 }}>该帧没有内联预览数据</div>
            )}
            <div style={LIGHTBOX_FOOT}>
              <span className="tnum text-3">
                {formatMicros(lightbox.timeMicros)} · {lightbox.path}
              </span>
              <Button variant="ghost" size="sm" icon="close" onClick={() => setOpenAt(null)}>关闭（Esc）</Button>
            </div>
          </div>
        </div>
      ) : null}
    </article>
  )
}
