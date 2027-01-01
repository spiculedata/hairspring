import { describe, expect, it } from 'vitest';
import { ranWithoutFaults, runConfig } from './runConfig';

describe('what a run was asked for', () => {
  it('says that the faults were left out only when the stored request does', () => {
    expect(ranWithoutFaults({ config_json: '{"target":"shop","seed":41,"without_faults":true}' })).toBe(true);
    for (const config_json of ['{"target":"shop","seed":41}', '{"without_faults":"yes"}', '[]', 'null', '{', undefined]) {
      expect(ranWithoutFaults({ config_json })).toBe(false);
    }
  });

  it('is empty when it cannot be read', () => {
    expect(runConfig({ config_json: '{' })).toEqual({});
  });
});
