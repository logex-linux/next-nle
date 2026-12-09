import React from 'react';
import { createRoot } from 'react-dom/client';
import './design-system/base.css';
import './design-system/components.css';
import './design-system/app.css';
import './design-system/panels.css';
/* Bundled NLE faces shared with the motion runtime (offline, OFL-1.1). */
import '../../../packages/motion-engine/fonts/fonts.css';
import App from './App';
import { resolveTheme, themeStylesheet } from './design-system/tokens';
import { app, loadPersistedUi } from './state/store';

// Design tokens are generated once (the Canvas timeline cannot read CSS per frame).
const tokens = document.createElement('style');
tokens.setAttribute('data-nle-tokens', '');
tokens.textContent = themeStylesheet();
document.head.prepend(tokens);

// macOS-only (DECISION-MACOS-ONLY): overlay titlebar is negotiated with the shell.
document.documentElement.dataset.platform = 'macos';
const titlebar = new URLSearchParams(location.search).get('titlebar') ?? (window as unknown as { __NLE_TITLEBAR__?: string }).__NLE_TITLEBAR__;
document.documentElement.dataset.titlebar = titlebar === 'overlay' ? 'overlay' : 'native';

loadPersistedUi();
document.documentElement.dataset.theme = resolveTheme(app.get().theme, matchMedia('(prefers-color-scheme: dark)').matches);

createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
);
