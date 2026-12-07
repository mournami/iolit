// Error codes: the service ends a known failure's text with `[CODE]`
// (see zapret_core::codes). The UI shows the text and the code apart.
import type { ErrorCode } from './generated/api';

const MARK = /\s*\[([A-Z]+(?:-[A-Z0-9]+)+)\]/;

export function splitCode(message: string): { text: string; code?: ErrorCode } {
  const found = MARK.exec(message);
  if (!found) return { text: message };
  return { text: message.replace(MARK, ''), code: found[1] as ErrorCode };
}
