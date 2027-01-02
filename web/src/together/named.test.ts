import { describe, expect, it } from 'vitest';
import { detail, trialRow } from '../trial/fixtures';
import { isQuotedIn, namedService } from './named';

const services = [1, 2].map((service) => ({ service, guest: { name: ['db', 'web'][service - 1] }, output_streams: [], output_omitted_bytes: { stdout: 0, stderr: 0 } }));
const of = (reason: string, verdict: 'violation' | 'pass' = 'violation') => detail({ trial: trialRow({ verdict, guest: { reason, failing_ids: [] } }), output_services: services });

describe('what a message names', () => {
  it('is the service that it is about, when the trial failed and has it', () => {
    expect(namedService(of('service web ended with code 3'))).toBe(2);
    expect(namedService(of('service cache ended with code 3'))).toBeUndefined();
    expect(namedService(of('the web service ended'))).toBeUndefined();
    expect(namedService(of('service web ended', 'pass'))).toBeUndefined();
  });

  it('is a line that it quotes whole', () => {
    expect(isQuotedIn('a\n  no space left \nb', 'ended: "no space left"')).toBe(true);
    expect(isQuotedIn('no space left on disk', 'ended: "no space left"')).toBe(false);
    expect(isQuotedIn('ok', 'ended: "ok"')).toBe(false);
  });
});
