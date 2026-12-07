import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import { CONTRACT_VERSION } from '@next-nle/contracts';

describe('desktop shell baseline', () => {
  it('loads the shared contract version', () => {
    assert.equal(CONTRACT_VERSION, '1.0.0');
  });
});
