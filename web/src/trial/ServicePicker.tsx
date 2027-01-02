import { escapeGuest } from '../guest/escape';
import { TEST_SERVICE } from '../wording';
import type { ServiceOutput } from './types';

const NAME_CHARS = 128;

/** An option holds text only, so the name is escaped here as GuestText would. */
export const nameOf = (s: Pick<ServiceOutput, 'guest'>): string =>
  escapeGuest(s.guest.name, NAME_CHARS)
    .segments.map((part) => part.text)
    .join('');

interface Props {
  services: readonly ServiceOutput[];
  service: number;
  onService: (service: number) => void;
}

/** Chooses whose output is shown, in a trial whose guest ran several services. */
export function ServicePicker({ services, service, onService }: Props) {
  return (
    <p className="row filters">
      <label>
        Service
        <select value={service} onChange={(e) => onService(Number(e.target.value))}>
          <option value={0}>{TEST_SERVICE}</option>
          {services.map((s) => (
            <option key={s.service} value={s.service}>
              {nameOf(s)}
            </option>
          ))}
        </select>
      </label>
    </p>
  );
}
