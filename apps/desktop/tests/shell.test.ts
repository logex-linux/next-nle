import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { CONTRACT_VERSION, MIN_COMPATIBLE_CONTRACT_VERSION } from '@next-nle/contracts';

describe('desktop shell baseline', () => {
  it('loads the shared contract version', () => {
    // M4 Sprint 2A (SYNC-M4-C03) raised the shared contract from 1.2.0 to 1.3.0.
    // The desktop lane targets the required bump; it is not disabled or relaxed.
    assert.equal(CONTRACT_VERSION, '1.3.0');
    assert.equal(MIN_COMPATIBLE_CONTRACT_VERSION, '1.0.0');
  });
});
