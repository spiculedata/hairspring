import { renderToString } from 'react-dom/server';
import { describe, expect, it } from 'vitest';
import { RerunsMark } from './RerunsMark';

const WORD = 'reproduced';
const html = (message: string) => renderToString(<RerunsMark message={message} />).replace(/<!-- -->/g, '');

describe('RerunsMark', () => {
  it('says in a list that not every rerun failed in the same way', () => {
    expect(html(`property violated at sched-seed 3 (x); ${WORD} 1/3 - not reproducible`)).toContain('(failed in the same way in 1 of 3 reruns)');
  });

  it('says nothing when all did, or when the message has no count', () => {
    for (const m of [`property violated at sched-seed 3 (x); ${WORD} 3/3`, 'order 17 was paid twice']) expect(html(m)).toBe('');
  });
});
