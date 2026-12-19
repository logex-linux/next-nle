/**
 * Director connection settings dialog — edits a `DirectorConfigUpdate`.
 *
 * `openai` channel: baseUrl / model / apiKey. `cli` channel: cliAgent.
 * The stored API key is never echoed back into the DOM: the password input
 * always starts empty and only a non-empty value is sent as `apiKey`, so an
 * empty field means "keep the stored key". `测试连接` probes the draft without
 * saving anything; `保存` writes it and closes on success.
 *
 * Drawing and local draft state only: the caller injects `onTest` / `onSave`
 * (typically `DirectorClient.testConnection` / `setConfig`).
 */
import { useEffect, useRef, useState, type CSSProperties } from 'react'
import { Button, Field, Segmented, Select } from '../design-system/components'
import type { CliAgentKind, DirectorChannel, DirectorConfig, DirectorConfigUpdate } from './types'

const CHANNEL_OPTIONS: Array<{ value: DirectorChannel; label: string; title: string }> = [
  { value: 'openai', label: 'OpenAI 兼容', title: '通过 HTTP 调用 OpenAI 兼容接口' },
  { value: 'cli', label: '本地 CLI', title: '通过本机 CLI 代理规划' },
]

const CLI_AGENT_OPTIONS: Array<{ value: CliAgentKind; label: string }> = [
  { value: 'pi', label: 'pi' },
  { value: 'codex', label: 'codex' },
  { value: 'claude', label: 'claude' },
]

const BACKDROP: CSSProperties = {
  position: 'fixed', inset: 0, zIndex: 70, display: 'grid', placeItems: 'center',
  padding: 24, background: 'rgba(0, 0, 0, 0.72)',
}
const DIALOG: CSSProperties = {
  display: 'grid', gap: 12, width: 'min(520px, 92vw)', maxHeight: '84vh', overflow: 'auto', padding: 14,
  background: 'var(--surface-2)', border: '1px solid var(--line-strong)', borderRadius: 10,
  boxShadow: 'var(--shadow-popover)', cursor: 'default',
}
const HEAD: CSSProperties = { display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 12 }
const FORM: CSSProperties = { display: 'grid', gap: 10 }
const FOOT: CSSProperties = { display: 'flex', alignItems: 'center', justifyContent: 'space-between', gap: 10, flexWrap: 'wrap' }
const ACTIONS: CSSProperties = { display: 'flex', alignItems: 'center', gap: 6, marginLeft: 'auto' }
const NOTE: CSSProperties = { display: 'flex', alignItems: 'flex-start', gap: 6, minWidth: 0 }
const OK_TEXT: CSSProperties = { color: 'var(--success)', wordBreak: 'break-word' }
const ERROR_TEXT: CSSProperties = { color: 'var(--danger)', wordBreak: 'break-word' }

function failureText(error: unknown): string {
  if (error && typeof error === 'object' && 'message' in error) {
    const message = (error as { message?: unknown }).message
    if (typeof message === 'string' && message) return message
  }
  return error instanceof Error ? error.message : String(error)
}

export interface ConnectionModalProps {
  /** Current stored config; `hasApiKey` only — the plaintext key is never sent to the renderer. */
  config: DirectorConfig
  /** Probes the draft without persisting it. */
  onTest: (update: DirectorConfigUpdate) => Promise<{ ok: boolean; message: string }>
  /** Persists the draft; called only after local validation passes. */
  onSave: (update: DirectorConfigUpdate) => Promise<void>
  /** Dismisses the dialog (Esc, backdrop, 取消 and a successful save). */
  onClose: () => void
}

export function ConnectionModal({ config, onTest, onSave, onClose }: ConnectionModalProps) {
  const dialogRef = useRef<HTMLDivElement | null>(null)
  const [channel, setChannel] = useState<DirectorChannel>(config.channel)
  const [baseUrl, setBaseUrl] = useState(config.baseUrl)
  const [model, setModel] = useState(config.model)
  const [cliAgent, setCliAgent] = useState<CliAgentKind>(config.cliAgent)
  const [apiKey, setApiKey] = useState('')
  const [testing, setTesting] = useState(false)
  const [saving, setSaving] = useState(false)
  const [result, setResult] = useState<{ ok: boolean; message: string } | null>(null)
  const [saveError, setSaveError] = useState<string | null>(null)

  // A stored-config change (e.g. saved from elsewhere) re-seeds the draft; the
  // API key field is deliberately left empty.
  useEffect(() => {
    setChannel(config.channel)
    setBaseUrl(config.baseUrl)
    setModel(config.model)
    setCliAgent(config.cliAgent)
  }, [config.channel, config.baseUrl, config.model, config.cliAgent])

  useEffect(() => {
    dialogRef.current?.focus()
  }, [])

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.key !== 'Escape') return
      event.preventDefault()
      onClose()
    }
    window.addEventListener('keydown', onKeyDown)
    return () => window.removeEventListener('keydown', onKeyDown)
  }, [onClose])

  const busy = testing || saving
  const needsHttp = channel === 'openai'
  const missingEndpoint = needsHttp && (baseUrl.trim() === '' || model.trim() === '')
  const endpointError = missingEndpoint ? 'Base URL 与模型不能为空' : undefined

  /** Only non-empty input is sent, so an empty field keeps the stored key. */
  function draft(): DirectorConfigUpdate {
    const key = apiKey.trim()
    return {
      channel,
      baseUrl: baseUrl.trim(),
      model: model.trim(),
      cliAgent,
      ...(key ? { apiKey: key } : {}),
    }
  }

  function pickChannel(next: DirectorChannel) {
    setChannel(next)
    setResult(null)
    setSaveError(null)
  }

  async function test() {
    if (busy || missingEndpoint) return
    setTesting(true)
    setResult(null)
    setSaveError(null)
    try {
      setResult(await onTest(draft()))
    } catch (error) {
      setResult({ ok: false, message: failureText(error) })
    } finally {
      setTesting(false)
    }
  }

  async function save() {
    if (busy || missingEndpoint) return
    setSaving(true)
    setSaveError(null)
    try {
      await onSave(draft())
      onClose()
    } catch (error) {
      setSaveError(failureText(error))
    } finally {
      setSaving(false)
    }
  }

  return (
    <div style={BACKDROP} role="presentation" onClick={onClose}>
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-label="导演连接设置"
        tabIndex={-1}
        style={DIALOG}
        onClick={(event) => event.stopPropagation()}
      >
        <header style={HEAD}>
          <strong>导演连接设置</strong>
          <Button variant="ghost" size="sm" icon="close" onClick={onClose}>关闭（Esc）</Button>
        </header>

        <div style={FORM}>
          <Field label="通道" hint={needsHttp ? 'OpenAI 兼容接口：Base URL + 模型 + API Key' : '本地 CLI 代理：使用本机已登录的 CLI'}>
            <Segmented<DirectorChannel> label="通道" value={channel} options={CHANNEL_OPTIONS} onChange={pickChannel} />
          </Field>

          {needsHttp ? (
            <>
              <Field label="Base URL">
                <input
                  className="input mono"
                  aria-label="Base URL"
                  value={baseUrl}
                  placeholder="https://api.openai.com/v1"
                  spellCheck={false}
                  autoComplete="off"
                  disabled={busy}
                  onChange={(event) => setBaseUrl(event.target.value)}
                />
              </Field>
              <Field label="模型" error={endpointError}>
                <input
                  className="input mono"
                  aria-label="模型"
                  value={model}
                  placeholder="gpt-4o-mini"
                  spellCheck={false}
                  autoComplete="off"
                  disabled={busy}
                  onChange={(event) => setModel(event.target.value)}
                />
              </Field>
              <Field
                label="API Key"
                hint={config.hasApiKey ? '已保存密钥 · 留空保持不变（不回显已存明文）' : '尚未保存密钥'}
              >
                <input
                  className="input mono"
                  type="password"
                  aria-label="API Key"
                  value={apiKey}
                  placeholder={config.hasApiKey ? '••••••••（留空保持不变）' : 'sk-…'}
                  spellCheck={false}
                  autoComplete="new-password"
                  disabled={busy}
                  onChange={(event) => setApiKey(event.target.value)}
                />
              </Field>
            </>
          ) : (
            <Field label="CLI 代理" hint="pi / codex / claude 之一，使用本机已安装且已登录的 CLI">
              <Select<CliAgentKind> label="CLI 代理" value={cliAgent} options={CLI_AGENT_OPTIONS} onChange={setCliAgent} />
            </Field>
          )}
        </div>

        <div style={FOOT}>
          <div style={NOTE}>
            {saveError ? (
              <span role="alert" style={ERROR_TEXT}>保存失败：{saveError}</span>
            ) : result ? (
              <span role="status" style={result.ok ? OK_TEXT : ERROR_TEXT}>
                {result.ok ? '连接成功' : '连接失败'}：{result.message}
              </span>
            ) : null}
          </div>
          <div style={ACTIONS}>
            <Button variant="secondary" icon="link" disabled={busy || missingEndpoint} onClick={() => void test()}>
              {testing ? '测试中…' : '测试连接'}
            </Button>
            <Button variant="primary" icon="check" disabled={busy || missingEndpoint} onClick={() => void save()}>
              {saving ? '保存中…' : '保存'}
            </Button>
          </div>
        </div>
      </div>
    </div>
  )
}
