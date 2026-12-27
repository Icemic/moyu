import type { SystemAppearance } from './bindings/SystemAppearance';
import type { SystemTheme } from './bindings/SystemTheme';
import type { WindowState } from './bindings/WindowState';
import { executePluginCommand } from './moyu';

export type { SystemAppearance, SystemTheme };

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

export async function getSystemAppearance(): Promise<SystemAppearance> {
  const result = await executePluginCommand('system', { subCommand: 'getSystemAppearance' });
  if (!result || typeof result !== 'object') {
    return { theme: null, accentColor: null };
  }
  const record = result as Record<string, unknown>;
  const theme: SystemTheme | null = record.theme === 'light' || record.theme === 'dark' ? record.theme : null;
  const accentColor = typeof record.accentColor === 'string' ? record.accentColor : null;
  return { theme, accentColor };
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
