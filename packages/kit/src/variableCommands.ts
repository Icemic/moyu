import type { JsonValue } from './bindings/serde_json/JsonValue';
import type { MaybePromise } from './commands';
import { reportRuntimeDebugVariableSet } from './debug/variableMonitor';
import { executePluginCommand } from './moyu';

/**
 * Write a scenario variable and notify the runtime debug monitor.
 *
 * Writing through `executePluginCommand('scenario', …)` directly bypasses the
 * `LOCAL` / `ARCHIVE` / `GLOBAL` sandbox proxies, so the editor would only see the
 * new value on the next snapshot. Prefer these helpers wherever game code sets a
 * variable outside a script block.
 */
export function setLocalVariable(name: string, value: JsonValue): MaybePromise {
  const result = executePluginCommand('scenario', {
    subCommand: 'setLocalVariable',
    name,
    value,
  });
  reportRuntimeDebugVariableSet('local', name, value);
  return result;
}

export function setVariable(name: string, value: JsonValue): MaybePromise {
  const result = executePluginCommand('scenario', {
    subCommand: 'setVariable',
    name,
    value,
  });
  reportRuntimeDebugVariableSet('archive', name, value);
  return result;
}

export function setPermanentVariable(name: string, value: JsonValue): MaybePromise {
  const result = executePluginCommand('scenario', {
    subCommand: 'setPermanentVariable',
    key: name,
    value,
  });
  reportRuntimeDebugVariableSet('global', name, value);
  return result;
}
