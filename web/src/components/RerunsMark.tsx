import { failureText, rerunsMark } from '../failureText';

/** Beside a failure in a list: how many reruns failed in the same way, when it was not all of them. */
export function RerunsMark({ message }: { message: string }) {
  const mark = rerunsMark(failureText(message));
  return mark === undefined ? null : <span className="muted"> {mark}</span>;
}
