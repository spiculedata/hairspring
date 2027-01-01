import { describe, expect, it } from 'vitest';
import { machineLines } from './abilities';

describe('the settings of a target', () => {
  it('name its faults, and say when only some services have any', () => {
    const lines = machineLines({ memory_mib: 1024, branch_limit: 5, checkpoint_at: 'ready', faults: { level: 'low', kinds: ['cut'] } });
    expect(lines.at(-1)).toBe('faults between the services: low (cut), experimental');
    const single = machineLines({ memory_mib: 1024, branch_limit: 5, checkpoint_at: 'ready', faults: { level: 'off', kinds: [] } });
    expect(single.at(-1)).toBe('faults between the services: only for services that are named, experimental');
  });
});
