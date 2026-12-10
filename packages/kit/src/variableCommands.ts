import type { JsonValue } from './bindings/serde_json/JsonValue';
import type { MaybePromise } from './commands';
import { reportRuntimeDebugVariableSet } from './debug/variableMonitor';
import { executePluginCommand } from './moyu';
import { resolveVariableKey } from './variables';

/**
 * Write a scenario variable and notify the runtime debug monitor.
 *
 * Writing through `executePluginCommand('scenario', …)` directly bypasses the
 * `LOCAL` / `ARCHIVE` / `GLOBAL` sandbox proxies, so the editor would only see the
 * new value on the next snapshot. Prefer these helpers wherever game code sets a
 * variable outside a script block.
 *
 * `name` accepts either the variable name or its storage id; the resolved id is
 * what reaches the engine and the debug monitor, which keys variables by id.
 */
export function setLocalVariable(name: string, value: JsonValue): MaybePromise {
  const key = resolveVariableKey('local', name);
  const result = executePluginCommand('scenario', {
    subCommand: 'setLocalVariable',
    name: key,
    value,
  });
  reportRuntimeDebugVariableSet('local', key, value);
  return result;
}

export function setVariable(name: string, value: JsonValue): MaybePromise {
  const key = resolveVariableKey('archive', name);
  const result = executePluginCommand('scenario', {
    subCommand: 'setVariable',
    name: key,
    value,
  });
  reportRuntimeDebugVariableSet('archive', key, value);
  return result;
}

export function setPermanentVariable(name: string, value: JsonValue): MaybePromise {
  const key = resolveVariableKey('global', name);
  const result = executePluginCommand('scenario', {
    subCommand: 'setPermanentVariable',
    key,
    value,
  });
  reportRuntimeDebugVariableSet('global', key, value);
  return result;
}
