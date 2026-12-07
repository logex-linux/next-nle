import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import project from '../fixtures/project.valid.json';
import command from '../fixtures/command.valid.json';
import rpcCatalog from '../fixtures/rpc-catalog.valid.json';
import qualityAudit from '../fixtures/quality-audit.valid.json';
import type {
  CommandEnvelope,
  McpToolsetCatalog,
  NextNleProject,
  QualityAudit,
} from '../src/index';

describe('generated contract type alignment', () => {
  it('loads canonical fixtures through the generated contract types', () => {
    const typedProject = project as unknown as NextNleProject;
    const typedCommand = command as unknown as CommandEnvelope;
    const typedCatalog = rpcCatalog as unknown as McpToolsetCatalog;
    const typedAudit = qualityAudit as unknown as QualityAudit;

    assert.equal(typedProject.schemaVersion, '1.0.0');
    assert.ok('expectedRevision' in typedCommand);
    assert.ok(typedCatalog.tiers.full.includes('motion.preview.frame'));
    assert.equal(typedAudit.renderer.pipeline, 'preview-frame-export-shared');
  });
});
