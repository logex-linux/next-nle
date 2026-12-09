/** Semantic retrieval over the shot index: role, tags, orientation, free text (中英). */
import type { NarrativeRole, ShotDefinition } from '@next-nle/contracts';

export interface ShotQuery {
  text?: string;
  role?: NarrativeRole | 'lower_third';
  tags?: string[];
  orientation?: '16:9' | '9:16' | '1:1';
  acceptsHandoff?: boolean;
}

export interface ShotMatch {
  shot: ShotDefinition;
  score: number;
  reasons: string[];
}

/** `lower_third` is requested as a contract role (see docs/SYNC.md); until then it maps to callout + tag. */
function roleMatches(shot: ShotDefinition, role: ShotQuery['role']): boolean {
  if (!role) return false;
  if (role === 'lower_third') return shot.semanticTags.includes('lower-third');
  return shot.narrativeRole === role;
}

function tokens(text: string): string[] {
  const lower = text.toLowerCase();
  const latin = lower.match(/[a-z0-9]+/g) ?? [];
  const cjk = [...lower.replace(/[^\u4e00-\u9fff]/g, '')];
  const bigrams: string[] = [];
  for (let i = 0; i < cjk.length - 1; i += 1) bigrams.push(cjk[i]! + cjk[i + 1]!);
  return [...latin, ...bigrams];
}

export function searchShots(shots: readonly ShotDefinition[], query: ShotQuery): ShotMatch[] {
  const queryTokens = query.text ? tokens(query.text) : [];
  const out: ShotMatch[] = [];
  for (const shot of shots) {
    if (query.orientation && !shot.supportedOrientations.includes(query.orientation)) continue;
    if (query.acceptsHandoff !== undefined && shot.continuity.acceptsHandoff !== query.acceptsHandoff) continue;
    let score = 0;
    const reasons: string[] = [];
    if (roleMatches(shot, query.role)) {
      score += 6;
      reasons.push(`role:${query.role}`);
    }
    for (const tag of query.tags ?? []) {
      if (shot.semanticTags.includes(tag)) {
        score += 3;
        reasons.push(`tag:${tag}`);
      }
    }
    if (queryTokens.length) {
      const haystack = `${shot.shotId} ${shot.title} ${shot.description} ${shot.semanticTags.join(' ')}`.toLowerCase();
      for (const t of queryTokens) {
        if (haystack.includes(t)) {
          score += 1;
          reasons.push(`text:${t}`);
        }
      }
    }
    if (!query.role && !query.tags?.length && !queryTokens.length) score = 1;
    if (score > 0) out.push({ shot, score, reasons });
  }
  return out.sort((a, b) => b.score - a.score || a.shot.shotId.localeCompare(b.shot.shotId));
}
