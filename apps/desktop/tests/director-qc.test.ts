/**
 * Director QC audit: shaped as packages/contracts/quality-audit.schema.json and
 * derived from the shared render entry, so a finding is a finding in the export.
 */
import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import Ajv from 'ajv';
import addFormats from 'ajv-formats';
import schema from '@next-nle/contracts/schemas/quality-audit.schema.json';
import type { MgClip, Project } from '@next-nle/contracts';
import { buildDemoProject } from '../src/mock/demo-project';
import { runDirectorAudit, safeRectOf, SUBJECT_OVERLAP_LIMIT } from '../src/qc/audit';

const ajv = new Ajv({ allErrors: true, strict: false });
addFormats(ajv);
const validate = ajv.compile(schema);

const demo = (): Project => structuredClone(buildDemoProject());
const mgClips = (p: Project): MgClip[] => p.tracks.flatMap((t) => t.clips).filter((c): c is MgClip => c.type === 'mg');

describe('director audit · schema', () => {
  it('validates against the contract schema for every MG clip and canvas', () => {
    const project = demo();
    for (const clip of mgClips(project)) {
      for (const orientation of ['16:9', '9:16', '1:1'] as const) {
        const { audit } = runDirectorAudit(project, clip, orientation);
        assert.ok(validate(audit), `${clip.shotId} ${orientation}: ${ajv.errorsText(validate.errors)}`);
        assert.equal(audit.schemaVersion, '1.1.0');
        assert.equal(audit.revision, project.revision);
        assert.equal(audit.renderer.platform, 'macos-arm64');
        assert.equal(audit.renderer.pipeline, 'preview-frame-export-shared');
        assert.deepEqual(
          audit.representativeFrames.map((f) => f.purpose),
          ['opening', 'action', 'result'],
        );
        assert.equal(audit.contactSheets.length, 1);
        assert.ok(audit.contactSheets[0]!.frameCount >= 3);
      }
    }
  });

  it('is deterministic: same inputs produce the same auditId, digests and score', () => {
    const project = demo();
    const clip = mgClips(project)[0]!;
    const a = runDirectorAudit(project, clip, '16:9');
    const b = runDirectorAudit(structuredClone(project), clip, '16:9');
    assert.equal(a.audit.auditId, b.audit.auditId);
    assert.equal(a.audit.finalFreezeFrame.sha256, b.audit.finalFreezeFrame.sha256);
    assert.deepEqual(a.audit.summary, b.audit.summary);
    assert.match(a.audit.renderer.handoffDigest, /^sha256:[a-f0-9]{64}$/);
    // A different revision is a different audit, never a stale reuse.
    assert.notEqual(runDirectorAudit({ ...project, revision: project.revision + 1 }, clip, '16:9').audit.auditId, a.audit.auditId);
  });

  it('maps every finding onto a closed schema category and keeps frame/time in sync', () => {
    const project = demo();
    const clip = mgClips(project)[2]!;
    const { audit, findings } = runDirectorAudit(project, clip, '16:9');
    const categories = new Set(['safe_area', 'subject_occlusion', 'layout_jump', 'continuity', 'determinism', 'export_parity']);
    for (const f of audit.checks) assert.ok(categories.has(f.category), f.category);
    for (const f of findings) {
      assert.equal(f.timeUs >= Number(clip.startMicros), true, `${f.checkId} time before clip start`);
      assert.equal(f.timeUs < Number(clip.startMicros) + Number(clip.durationMicros) + 1, true);
    }
    assert.equal(audit.checks.length, findings.length);
    assert.equal(audit.summary.failed, findings.filter((f) => f.status === 'fail').length);
  });

  it('summarizes by status counts, not by "everything that is not a failure"', () => {
    const project = demo();
    const clip = mgClips(project).find((c) => c.shotId === 'focus-handoff-bridge')!;
    const { audit, findings } = runDirectorAudit(project, clip, '16:9');
    const passed = findings.filter((f) => f.status === 'pass').length;
    const warnings = findings.filter((f) => f.severity === 'warning').length;
    assert.equal(audit.summary.passed, passed);
    assert.equal(audit.summary.warnings, warnings);
    // Same formula as Agent A's audit: score = 100 × passed / total.
    assert.equal(audit.summary.score, findings.length ? Math.round((passed / findings.length) * 100) : 100);
    // A pass with a warning must still be reported as a warning, never silently dropped.
    if (warnings > 0) assert.equal(audit.status, 'pass');
  });
});

describe('director audit · findings and fixes', () => {
  it('reports the real defects of a deliberately broken handoff, with undoable fixes', () => {
    const project = demo();
    const clip = mgClips(project).find((c) => c.name.includes('接力'))!;
    // Break the relay and push the focus off-screen.
    clip.handoff = { ...clip.handoff, focusX: 1.8, outgoing: undefined } as MgClip['handoff'];
    const { findings } = runDirectorAudit(project, clip, '16:9');
    const ids = findings.map((f) => f.checkId);
    assert.ok(ids.includes('safe_area-handoff-focusX'), ids.join(', '));
    assert.ok(ids.includes('continuity-handoff-outgoing'), ids.join(', '));
    const focusFix = findings.find((f) => f.checkId === 'safe_area-handoff-focusX')!.fix!;
    const relayFix = findings.find((f) => f.checkId === 'continuity-handoff-outgoing')!.fix!;
    for (const fix of [focusFix, relayFix]) {
      assert.equal(fix.body.type, 'timeline.update_clip');
      assert.equal((fix.body as { clipId: string }).clipId, clip.id);
    }
    // The clamp fix really produces a legal value.
    const patched = (focusFix.body as { patch: { value: Record<string, unknown> } }).patch.value;
    assert.equal(patched.focusX, 1);
  });

  it('flags invalid props and offers the shot defaults as the fix', () => {
    const project = demo();
    const clip = mgClips(project)[0]!;
    clip.props = { ...clip.props, headline: '' };
    const { findings } = runDirectorAudit(project, clip, '16:9');
    const invalid = findings.find((f) => f.checkId === 'safe_area-props-invalid');
    assert.ok(invalid, findings.map((f) => f.checkId).join(', '));
    assert.equal(invalid!.status, 'fail');
    assert.ok((invalid!.fix!.body as { patch: { path: string } }).patch.path === '/props');
  });

  it('reports subject occlusion when a critical element sits on the subject box', () => {
    const project = demo();
    const clip = mgClips(project).find((c) => c.shotId === 'speaker-lower-third') ?? mgClips(project)[0]!;
    // A subject anchor covering the whole frame: every critical element overlaps it.
    const start = Number(clip.startMicros);
    project.semanticAnchors.push({
      id: '00000000-0000-4000-8000-0000000000aa',
      kind: 'subject',
      label: '全幅主体',
      startMicros: String(start),
      endMicros: String(start + Number(clip.durationMicros)),
      confidence: 1,
      bbox: { x: 0, y: 0, width: 1, height: 1 },
    } as Project['semanticAnchors'][number]);
    const { findings, audit } = runDirectorAudit(project, clip, '16:9');
    const occlusion = findings.filter((f) => f.category === 'subject_occlusion');
    assert.ok(occlusion.length > 0, 'expected occlusion findings under a full-frame subject');
    assert.ok(occlusion.some((f) => f.rect !== null), 'occlusion findings carry the offending box');
    assert.equal(audit.motionWindows[0]!.metrics.subjectOcclusions, occlusion.filter((f) => f.status === 'fail').length);
    assert.ok(SUBJECT_OVERLAP_LIMIT > 0 && SUBJECT_OVERLAP_LIMIT < 1);
  });

  it('reports a cover frame that has no readable text on frame 0', () => {
    const project = demo();
    const clip = mgClips(project).find((c) => c.shotId === 'focus-handoff-bridge')!;
    const { cover, findings } = runDirectorAudit(project, clip, '16:9');
    if (!cover.readable) assert.ok(findings.some((f) => f.checkId === 'continuity-opening-readability'));
    else assert.equal(findings.some((f) => f.checkId === 'continuity-opening-readability'), false);
  });

  it('exposes the canvas and safe rect for the preview highlight', () => {
    const project = demo();
    const { width, height, rect } = safeRectOf(project, '9:16');
    assert.deepEqual([width, height], [1080, 1920]);
    assert.ok(rect.width > 0 && rect.width < width);
    assert.ok(rect.x >= 0 && rect.y >= 0);
  });
});
