import type { WindowState } from './bindings/WindowState';
import { executePluginCommand } from './moyu';

export async function startDragWindow(): Promise<void> {
  await executePluginCommand('system', { subCommand: 'startDragWindow' });
}

export async function readClipboardText(): Promise<string | null> {
  const text = await executePluginCommand('system', { subCommand: 'readClipboard' });
  return typeof text === 'string' ? text : null;
}

export async function writeClipboardText(text: string): Promise<void> {
  await executePluginCommand('system', { subCommand: 'writeClipboard', text });
}

export async function getWindowState(): Promise<WindowState> {
  return (await executePluginCommand('system', { subCommand: 'getWindowState' })) as WindowState;
}

export async function setWindowState(state: WindowState): Promise<void> {
  await executePluginCommand('system', { subCommand: 'setWindowState', state });
}

export async function setWindowTitle(title: string): Promise<void> {
  await executePluginCommand('system', { subCommand: 'setTitle', title });
}

export async function quit(): Promise<void> {
  await executePluginCommand('system', { subCommand: 'quit' });
}
