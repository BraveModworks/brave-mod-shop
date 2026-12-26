// Confirmation prompts drawn by the manager (src-tauri/src/prompt.rs).
// Rust opens a separate prompt window over the manager and injects the request
// as window.__BMW_PROMPT__. Only that window may answer.
import { invoke } from '@tauri-apps/api/core';
import { isMessage, type Message } from './i18n.svelte';

export type PromptTone = 'info' | 'warning';

export interface PromptRequest {
  prompt: {
    tone: PromptTone;
    title: Message;
    body: Message;
    confirm: Message;
    facts: { label: Message; value: string }[];
    tags: { label: Message; items: string[] } | null;
  };
  appearance: { theme: 'dark' | 'light' | 'system'; reducedMotion: 'system' | 'always' | 'never'; locale: string };
  rounded: boolean;
  drawsHidden: boolean;
}

const record = (value: unknown): value is Record<string, unknown> => !!value && typeof value === 'object' && !Array.isArray(value);
const strings = (value: unknown): value is string[] => Array.isArray(value) && value.every((item) => typeof item === 'string');

/** Checks the injected request so a malformed one is cancelled instead of drawn. */
export function readPromptRequest(value: unknown): PromptRequest | null {
  if (!record(value) || !record(value.prompt) || !record(value.appearance)) return null;
  const { prompt: p, appearance: a } = value;
  const facts = Array.isArray(p.facts) ? p.facts : null;
  const tags = p.tags === null ? null : record(p.tags) ? p.tags : undefined;
  if (
    (p.tone !== 'info' && p.tone !== 'warning') ||
    !isMessage(p.title) || !isMessage(p.body) || !isMessage(p.confirm) ||
    !facts?.every((f) => record(f) && isMessage(f.label) && typeof f.value === 'string') ||
    tags === undefined || (tags && (!isMessage(tags.label) || !strings(tags.items))) ||
    !['dark', 'light', 'system'].includes(String(a.theme)) ||
    !['system', 'always', 'never'].includes(String(a.reducedMotion)) ||
    typeof a.locale !== 'string' || typeof value.drawsHidden !== 'boolean'
  ) return null;
  return value as unknown as PromptRequest;
}

/** Shows the prompt window. */
export const promptReady = () => invoke<void>('prompt_ready');

/** Sends the answer; Rust closes the window and returns focus to the manager. */
export const answerPrompt = (accepted: boolean) => invoke<void>('prompt_answer', { accepted });
