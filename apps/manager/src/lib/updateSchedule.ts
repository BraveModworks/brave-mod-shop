// When to look for mod updates, and what the last look found. Checking only reads
// listings: installing always goes through the manager's own confirmation.
export type FoundUpdate = {
  id: string; versionId: string; version: string; size: number | null; builds: string; changelog: string;
};
/** `missed` lists installed mods whose releases couldn't be read. */
export type LastCheck = { at: number; brave: string | null; found: FoundUpdate[]; missed: string[] };

const HOUR = 3_600_000;
const INTERVALS: Record<string, number> = { daily: 24 * HOUR, sixHours: 6 * HOUR };
const KEY = 'bmw.modUpdates';
const MAX_MODS = 128;

export function checkDue(
  choice: { mode: string; frequency: string }, last: LastCheck | null, now: number,
  brave: string | null, checkedSinceOpen: boolean
): boolean {
  if (choice.mode === 'disabled') return false;
  const interval = INTERVALS[choice.frequency];
  if (!interval) return !checkedSinceOpen;
  // A clock that moved back would otherwise postpone checks indefinitely.
  if (!last || now < last.at) return true;
  if (choice.frequency === 'daily' && brave && last.brave && brave !== last.brave) return true;
  return now - last.at >= interval;
}

const text = (value: unknown, max: number): value is string =>
  typeof value === 'string' && value.length > 0 && value.length <= max;

function isFound(value: unknown): value is FoundUpdate {
  if (typeof value !== 'object' || value === null) return false;
  const { id, versionId, version, size, builds, changelog } = value as Record<string, unknown>;
  return text(id, 128) && text(versionId, 36) && text(version, 128) &&
    (size === null || typeof size === 'number') &&
    typeof builds === 'string' && typeof changelog === 'string';
}

/** The saved result, or null when it is missing or was changed into something else. */
export function loadLastCheck(): LastCheck | null {
  try {
    const saved: unknown = JSON.parse(localStorage.getItem(KEY) ?? 'null');
    if (typeof saved !== 'object' || saved === null) return null;
    const { at, brave, found, missed } = saved as Record<string, unknown>;
    if (typeof at !== 'number' || !Number.isFinite(at) || !(brave === null || text(brave, 40)) ||
      !Array.isArray(found) || found.length > MAX_MODS || !found.every(isFound) ||
      !Array.isArray(missed) || missed.length > MAX_MODS || !missed.every((id) => text(id, 128))) return null;
    return { at, brave, found, missed };
  } catch {
    return null;
  }
}

export function saveLastCheck(last: LastCheck) {
  try { localStorage.setItem(KEY, JSON.stringify(last)); }
  catch { /* Only costs one extra check the next time the manager opens. */ }
}
