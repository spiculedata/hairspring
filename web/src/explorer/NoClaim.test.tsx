import { readFileSync } from 'node:fs';
import { renderToString } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { NoClaim } from './NoClaim';
import { NO_CLAIM_INTRO, plainReasons } from './claimReasons';

const NOT_DECLARED = 'label not declared: the arm has no knowledge list, so it is incomplete and makes no claim';
const text = (withheld: string[]) => renderToString(<NoClaim withheld={withheld} />).replace(/<[^>]*>/g, '');

describe('NoClaim', () => {
  it('says in plain words what is missing, and keeps the exact words one step away', () => {
    const plain = plainReasons([NOT_DECLARED])[0];
    expect(plain).not.toMatch(/\barm\b|knowledge list|label/);
    expect(plain).toContain('what was known about a bug beforehand');
    const html = renderToString(<NoClaim withheld={[NOT_DECLARED]} />);
    expect(html.indexOf(NOT_DECLARED)).toBeGreaterThan(html.indexOf('<summary>'));
    expect(text([NOT_DECLARED])).toContain(NO_CLAIM_INTRO);
  });

  it('gives every reason its own line, in order, and shows one it does not know as sent', () => {
    const html = renderToString(<NoClaim withheld={[NOT_DECLARED, 'a reason of a newer server']} />);
    expect(html.match(/<li>/g)).toHaveLength(2);
    expect(plainReasons([NOT_DECLARED, 'a reason of a newer server'])[1]).toBe('a reason of a newer server');
  });

  it('knows every reason the server can send', () => {
    const read = (p: string) => readFileSync(new URL(`../../../crates/${p}`, import.meta.url), 'utf8');
    const sources = [read('hairspring-props/src/claim_text.rs'), read('hairspring-service/src/claims.rs'), read('hairspring-service/src/claim_view.rs')].join('\n');
    const sent = [
      ...[...sources.matchAll(/^(?:pub )?const (?!CHIP)[A-Z_]+: &str =\s*"([^"]+)"/gm)].map((m) => m[1]),
      ...[...sources.matchAll(/(?:reasons|withheld)\.push\(\s*"([^"]+)"/g)].map((m) => m[1]),
      ...[...sources.matchAll(/format!\("(the run did not complete[^"]*)"/g)].map((m) => m[1]),
    ] as string[];
    expect(sent.length).toBeGreaterThanOrEqual(9);
    for (const reason of sent) expect(plainReasons([reason])[0], reason).not.toBe(reason);
  });

  it('gives no reasons while the run goes on: they are only true of a finished one', () => {
    const html = renderToString(<NoClaim withheld={['the run did not complete: running', 'no trial data was stored']} live />);
    expect(html).toContain('The run has not finished');
    expect(html).not.toMatch(/stopped|stored|<details/);
  });

  it('says only the first sentence when no reason was sent', () => {
    expect(text([]).trim()).toBe(NO_CLAIM_INTRO);
  });
});
