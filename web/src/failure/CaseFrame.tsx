import type { ReactNode } from 'react';
import { Crumbs, type Crumb } from '../components/Crumbs';
import { GuestText } from '../components/GuestText';
import { plainReasons } from '../explorer/claimReasons';
import { BranchOf } from '../runRequest/MomentText';
import type { NavItem } from '../trial/navItems';
import { TrialNav } from '../trial/TrialNav';
import type { Run } from '../types';
import { CHIP_LABEL_NOT_DECLARED, LABEL_LEAD } from '../wording';
import type { Answer } from './answer';
import { MORE_SUMMARY } from './answerWording';
import './failure.css';

const MESSAGE_CHARS = 300;

/** The answer first: what happened in the program's words, and its most important limit. Every other limit is one press away. */
function AnswerPart({ answer, labelNotDeclared }: { answer: Answer; labelNotDeclared: boolean }) {
  const more = [...answer.more, ...(labelNotDeclared ? [[LABEL_LEAD, ...plainReasons([CHIP_LABEL_NOT_DECLARED])].join(' ')] : [])];
  return (
    <div className="case-answer">
      {answer.message !== undefined && (
        <p className={answer.failed ? 'case-message case-failed' : 'case-message'}>
          <GuestText text={answer.message} max={MESSAGE_CHARS} />
        </p>
      )}
      <p className="case-limit">{answer.limit}</p>
      {answer.hint !== undefined && <p>{answer.hint}</p>}
      {more.length > 0 && (
        <details className="case-more">
          <summary>{MORE_SUMMARY}</summary>
          <ul>
            {more.map((m) => (
              <li key={m}>{m}</li>
            ))}
          </ul>
        </details>
      )}
    </div>
  );
}

export interface CaseFrameProps {
  readonly trail: readonly Crumb[];
  readonly answer: Answer;
  /** The run, once it has loaded: a branch says that it is one. */
  readonly run?: Run;
  readonly labelNotDeclared?: boolean;
  /** What changes how the result may be read: never behind the line that opens. */
  readonly warnings?: readonly string[];
  /** The one thing to do first. It stands under the answer at every width. */
  readonly action?: ReactNode;
  readonly facts: ReactNode;
  /** Where the trial stands among those of its run. */
  readonly place?: ReactNode;
  readonly nav: readonly NavItem[];
  readonly evidence: ReactNode;
  /** What can be done with it. Left out of a plain render. */
  readonly side?: ReactNode;
}

/** The one page of a failure or a trial: the answer over its whole width, then what was recorded, and beside it what to do next. */
export function CaseFrame({ trail, answer, run, labelNotDeclared = false, warnings = [], action, facts, place, nav, evidence, side }: CaseFrameProps) {
  return (
    <div className="case">
      <header className="case-header">
        <Crumbs trail={trail} />
        <h1>{answer.title}</h1>
        {run !== undefined && <BranchOf run={run} />}
        {warnings.length > 0 && (
          <ul className="chips" aria-label="Warnings">
            {warnings.map((w) => (
              <li key={w} className="chip chip-warn">
                {w}
              </li>
            ))}
          </ul>
        )}
        <AnswerPart answer={answer} labelNotDeclared={labelNotDeclared} />
        {action}
        <dl className="facts facts-row case-facts">{facts}</dl>
        {place}
        <TrialNav items={nav} />
      </header>
      <div className={side === undefined ? undefined : 'case-columns'}>
        <div className="case-evidence">{evidence}</div>
        {side !== undefined && <div className="case-side">{side}</div>}
      </div>
    </div>
  );
}
