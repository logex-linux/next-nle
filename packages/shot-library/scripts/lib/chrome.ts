/**
 * Minimal headless Chromium driver over the DevTools protocol using Node's
 * built-in WebSocket (Node >= 22). No npm dependency. Used for QC evidence,
 * pixel sampling and the frame-server export bridge.
 */
import { spawn, type ChildProcess } from 'node:child_process';
import { existsSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import path from 'node:path';

export function findChrome(): string {
  const candidates = [
    process.env.NEXT_NLE_CHROME,
    ...(process.platform === 'darwin'
      ? [
          '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
          '/Applications/Chromium.app/Contents/MacOS/Chromium',
          '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge',
        ]
      : process.platform === 'win32'
        ? [
            path.join(process.env['PROGRAMFILES'] ?? 'C:\\Program Files', 'Google/Chrome/Application/chrome.exe'),
            path.join(process.env['PROGRAMFILES(X86)'] ?? 'C:\\Program Files (x86)', 'Google/Chrome/Application/chrome.exe'),
            path.join(process.env['PROGRAMFILES(X86)'] ?? 'C:\\Program Files (x86)', 'Microsoft/Edge/Application/msedge.exe'),
            path.join(process.env['PROGRAMFILES'] ?? 'C:\\Program Files', 'Microsoft/Edge/Application/msedge.exe'),
          ]
        : ['/usr/bin/google-chrome', '/usr/bin/chromium', '/usr/bin/chromium-browser']),
  ].filter((p): p is string => Boolean(p));
  const found = candidates.find((p) => existsSync(p));
  if (!found) throw new Error('No Chromium-based browser found. Set NEXT_NLE_CHROME to its executable path.');
  return found;
}

type Pending = { resolve: (v: any) => void; reject: (e: Error) => void };

export class CdpSession {
  constructor(
    private readonly browser: Browser,
    readonly sessionId: string,
  ) {}
  send<T = any>(method: string, params: Record<string, unknown> = {}): Promise<T> {
    return this.browser.send<T>(method, params, this.sessionId);
  }
  waitFor(method: string): Promise<any> {
    return this.browser.waitFor(method, this.sessionId);
  }
}

export class Browser {
  private nextId = 1;
  private readonly pending = new Map<number, Pending>();
  private readonly waiters: Array<{ method: string; sessionId?: string; resolve: (v: any) => void }> = [];
  private constructor(
    private readonly proc: ChildProcess,
    private readonly ws: WebSocket,
    private readonly profileDir: string,
  ) {
    ws.addEventListener('message', (event) => {
      const msg = JSON.parse(String(event.data));
      if (msg.id !== undefined) {
        const p = this.pending.get(msg.id);
        if (!p) return;
        this.pending.delete(msg.id);
        if (msg.error) p.reject(new Error(`${msg.error.message} (${msg.error.code})`));
        else p.resolve(msg.result);
        return;
      }
      const i = this.waiters.findIndex((w) => w.method === msg.method && (w.sessionId === undefined || w.sessionId === msg.sessionId));
      if (i >= 0) this.waiters.splice(i, 1)[0]!.resolve(msg.params);
    });
  }

  static async launch(): Promise<Browser> {
    const profileDir = mkdtempSync(path.join(tmpdir(), 'next-nle-chrome-'));
    const proc = spawn(
      findChrome(),
      [
        '--headless=new',
        '--disable-gpu',
        '--hide-scrollbars',
        '--mute-audio',
        '--no-first-run',
        '--no-default-browser-check',
        '--disable-extensions',
        '--disable-background-networking',
        '--force-color-profile=srgb',
        '--font-render-hinting=none',
        '--force-device-scale-factor=1',
        `--user-data-dir=${profileDir}`,
        '--remote-debugging-port=0',
        'about:blank',
      ],
      { stdio: ['ignore', 'ignore', 'pipe'] },
    );
    const wsUrl = await new Promise<string>((resolve, reject) => {
      let buf = '';
      const timer = setTimeout(() => reject(new Error('Timed out waiting for DevTools endpoint')), 20000);
      proc.stderr!.on('data', (chunk: Buffer) => {
        buf += chunk.toString('utf8');
        const m = /DevTools listening on (ws:\/\/\S+)/.exec(buf);
        if (m) {
          clearTimeout(timer);
          resolve(m[1]!);
        }
      });
      proc.on('exit', (code) => reject(new Error(`Chrome exited early with code ${code}`)));
    });
    const ws = new WebSocket(wsUrl);
    await new Promise<void>((resolve, reject) => {
      ws.addEventListener('open', () => resolve(), { once: true });
      ws.addEventListener('error', () => reject(new Error('DevTools socket error')), { once: true });
    });
    return new Browser(proc, ws, profileDir);
  }

  send<T = any>(method: string, params: Record<string, unknown> = {}, sessionId?: string): Promise<T> {
    const id = this.nextId++;
    const payload: Record<string, unknown> = { id, method, params };
    if (sessionId) payload.sessionId = sessionId;
    return new Promise<T>((resolve, reject) => {
      this.pending.set(id, { resolve, reject });
      this.ws.send(JSON.stringify(payload));
    });
  }

  waitFor(method: string, sessionId?: string): Promise<any> {
    return new Promise((resolve) => this.waiters.push({ method, sessionId, resolve }));
  }

  async newPage(width: number, height: number, options: { transparent?: boolean } = {}): Promise<Page> {
    const { targetId } = await this.send<{ targetId: string }>('Target.createTarget', { url: 'about:blank' });
    const { sessionId } = await this.send<{ sessionId: string }>('Target.attachToTarget', { targetId, flatten: true });
    const session = new CdpSession(this, sessionId);
    await session.send('Page.enable');
    await session.send('Runtime.enable');
    await session.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
    if (options.transparent) {
      await session.send('Emulation.setDefaultBackgroundColorOverride', { color: { r: 0, g: 0, b: 0, a: 0 } });
    }
    return new Page(session, targetId, this);
  }

  async close(): Promise<void> {
    try {
      await this.send('Browser.close');
    } catch {
      /* already closing */
    }
    this.ws.close();
    await new Promise((r) => setTimeout(r, 150));
    this.proc.kill();
    try {
      rmSync(this.profileDir, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
    } catch {
      /* best-effort temporary profile cleanup */
    }
  }
}

export class Page {
  constructor(
    readonly session: CdpSession,
    readonly targetId: string,
    private readonly browser: Browser,
  ) {}

  async goto(url: string): Promise<void> {
    const loaded = this.session.waitFor('Page.loadEventFired');
    await this.session.send('Page.navigate', { url });
    await loaded;
  }

  async evaluate<T = unknown>(expression: string): Promise<T> {
    const res = await this.session.send('Runtime.evaluate', { expression, awaitPromise: true, returnByValue: true });
    if (res.exceptionDetails) {
      throw new Error(`Page evaluation failed: ${res.exceptionDetails.exception?.description ?? res.exceptionDetails.text}`);
    }
    return res.result.value as T;
  }

  async resize(width: number, height: number): Promise<void> {
    await this.session.send('Emulation.setDeviceMetricsOverride', { width, height, deviceScaleFactor: 1, mobile: false });
  }

  /** PNG bytes of the given clip (CSS px == device px at scale factor 1). */
  async screenshot(clip: { x: number; y: number; width: number; height: number }): Promise<Buffer> {
    const res = await this.session.send<{ data: string }>('Page.captureScreenshot', {
      format: 'png',
      fromSurface: true,
      captureBeyondViewport: true,
      clip: { ...clip, scale: 1 },
    });
    return Buffer.from(res.data, 'base64');
  }

  async close(): Promise<void> {
    await this.browser.send('Target.closeTarget', { targetId: this.targetId });
  }
}
