/** What the run this trial belongs to says about how it ended, when the page could load it. */
export interface RunContext {
  readonly stoppedAtFirstFailure: boolean;
  readonly completionLabel: string;
  /** The run says that no label was declared for it. Not known counts as no. */
  readonly labelNotDeclared?: boolean;
}
