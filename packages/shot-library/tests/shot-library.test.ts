import assert from 'node:assert/strict';
import { describe, it } from 'node:test';
import Ajv from 'ajv';
import addFormats from 'ajv-formats';
import schema from '@next-nle/contracts/schemas/shot-library.schema.json';
import { findShot, shotLibrary } from '../src/index';

const ajv = new Ajv({ allErrors: true, strict: false });
addFormats(ajv);
const validate = ajv.compile(schema);

describe('shot library', () => {
  it('conforms to the shared shot-library schema', () => {
    assert.equal(validate(shotLibrary), true);
    assert.equal(validate.errors, null);
  });

  it('contains the M1 hook shot and supports all launch orientations', () => {
    const shot = findShot('kinetic-hook-card');
    assert.ok(shot);
    assert.equal(shot.narrativeRole, 'hook');
    assert.deepEqual(shot.supportedOrientations, ['16:9', '9:16', '1:1']);
  });
});
