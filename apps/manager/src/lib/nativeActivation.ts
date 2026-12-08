import type { RegularStatus } from './api';

export const activationSteps = ['checking', 'restoring', 'closing', 'preparing', 'launching', 'confirming'] as const;
export type ActivationStep = (typeof activationSteps)[number];

export type NativeActivation = {
  step: ActivationStep;
  restoring: boolean;
  outcome: 'pending' | 'ready' | 'failed';
  error?: string;
};

export function observeActivation(progress: NativeActivation | null, phase: RegularStatus['phase']): NativeActivation | null {
  if (!progress) return null;
  if (progress.outcome === 'ready') return phase === 'running' ? progress : null;
  if (progress.outcome === 'failed') return progress;
  if (phase === 'running') return { ...progress, outcome: 'ready' };
  if (phase === 'off' || phase === 'recovery') return { ...progress, outcome: 'failed' };
  return progress;
}
