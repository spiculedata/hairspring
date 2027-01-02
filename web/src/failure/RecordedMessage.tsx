import { GuestText } from '../components/GuestText';
import { GUEST_MAX_EXPANDED } from '../guest/escape';
import { MESSAGE_SUMMARY } from './sideWording';

/** The message as it was recorded, whole. The headline of the page leaves out how often, in which process and at which count. */
export function RecordedMessage({ text }: { text: string }) {
  return (
    <details>
      <summary>{MESSAGE_SUMMARY}</summary>
      <pre className="log log-wrap" tabIndex={0} role="group" aria-label={MESSAGE_SUMMARY}><GuestText text={text} max={GUEST_MAX_EXPANDED} /></pre>
    </details>
  );
}
