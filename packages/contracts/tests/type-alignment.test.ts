import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import project from '../fixtures/project.valid.json';
import projectV11 from '../fixtures/project-v11.valid.json';
import command from '../fixtures/command.valid.json';
import commandV11 from '../fixtures/command-v11.valid.json';
import rpcCatalog from '../fixtures/rpc-catalog.valid.json';
import rpcCatalogV11 from '../fixtures/rpc-catalog-v11.valid.json';
import qualityAudit from '../fixtures/quality-audit.valid.json';
import type {
  CommandEnvelope,
  EditorCommand,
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

  it('exposes the approved v1.1 additive surface without rejecting v1 fixtures', () => {
    const typedProjectV11 = projectV11 as unknown as NextNleProject;
    const typedCommandV11 = commandV11 as unknown as EditorCommand;
    const typedCatalogV11 = rpcCatalogV11 as unknown as McpToolsetCatalog;

    assert.equal(typedProjectV11.schemaVersion, '1.1.0');
    assert.equal(typedProjectV11.checkpoints?.[0].name, 'hook-in');
    assert.equal(typedProjectV11.tracks[0].clips[0].type, 'footage');
    assert.equal(typedCommandV11.body.type, 'transaction.apply');
    assert.ok(typedCatalogV11.tiers.full.includes('media.probe'));
    assert.ok(typedCatalogV11.tiers.full.includes('media.export.status'));
    assert.ok(typedCatalogV11.tiers.full.includes('motion.composite.compile'));
  });
});
