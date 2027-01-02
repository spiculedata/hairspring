import { plural } from '../wording';
import type { WebhookOn } from '../types';

/** What the Workers page says of the message that the server sends when a run ends. */
export const MESSAGES_HEADING = 'Messages when a run ends';
export const MESSAGES_OFF = 'Off. Whoever starts the server can have it send one with --webhook-url.';
export const NOT_DELIVERED = 'Not delivered';
export const SINCE_START = 'Counted since the server started. At most the last 20 that did not arrive are listed.';

export const messagesTo = (runs: string, to: string): string =>
  runs === 'all' ? `A message goes to ${to} for every run that ends.` : `A message goes to ${to} for every run that fails or ends in an error.`;

export const attemptsMade = (n: number): string => plural(n, 'attempt', 'attempts');

export const messagesLine = ({ sent, failed, dropped, waiting }: Pick<WebhookOn, 'sent' | 'failed' | 'dropped' | 'waiting'>): string =>
  `${plural(sent, 'message', 'messages')} delivered, ${failed} not delivered, ${waiting} waiting.${dropped === 0 ? '' : ` ${dropped} not sent, because too many were waiting or the server was stopping.`}`;
