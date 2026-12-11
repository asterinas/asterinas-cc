// A native file dialog always blurs the window on macOS, and that blur does not mean
// the user left settings. A counter exposes the "dialog in progress" fact to the
// commit logic so it skips the whole commit.
let depth = 0;

export function suspendSettingsCommit(): void {
  depth += 1;
}

export function resumeSettingsCommit(): void {
  depth = Math.max(0, depth - 1);
}

export function isSettingsCommitSuspended(): boolean {
  return depth > 0;
}

/** Test-only: reset the counter so cases cannot affect each other. */
export function resetSettingsCommitSuspension(): void {
  depth = 0;
}
