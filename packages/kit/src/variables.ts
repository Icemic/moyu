import { executePluginCommand } from './moyu';
import { reportRuntimeDebugVariablesSet } from './debug/variableMonitor';
import type { JsonValue } from './bindings/serde_json/JsonValue';

const VARIABLES_DATA_ASSET_PATH = 'assets:///data/variables.json';

/** Scopes whose defaults are seeded from the variables document on startup. */
type DefaultedVariableScope = 'archive' | 'global';

type VariableDefinition = {
  id: string;
  name: string;
  defaultValue: JsonValue;
};

type VariablesDocument = {
  local: VariableDefinition[];
  archive: VariableDefinition[];
  global: VariableDefinition[];
};

function normalizeVariableDefinitions(value: unknown): VariableDefinition[] {
  if (!Array.isArray(value)) {
    return [];
  }

  return value.flatMap((entry) => {
    if (!entry || typeof entry !== 'object') {
      return [];
    }

    const definition = entry as {
      id?: unknown;
      name?: unknown;
      defaultValue?: unknown;
    };

    if (typeof definition.id !== 'string' || definition.id.length === 0) {
      return [];
    }

    // Projects that predate variable names (or hand-written data files) have no
    // name to expose to scripts, so the id doubles as the script-facing key.
    const name =
      typeof definition.name === 'string' && definition.name.length > 0 ? definition.name : definition.id;

    return [{ id: definition.id, name, defaultValue: definition.defaultValue as JsonValue }];
  });
}

export type VariableKeyScope = 'local' | 'archive' | 'global';

type VariableNameMaps = Record<VariableKeyScope, Map<string, string>>;

let variableNameMaps: VariableNameMaps = createEmptyNameMaps();

function createEmptyNameMaps(): VariableNameMaps {
  return { local: new Map(), archive: new Map(), global: new Map() };
}

/**
 * Cache the script-facing name of every variable so the sandbox can resolve
 * `LOCAL.<name>` to the storage id without touching the filesystem per access.
 */
function captureVariableNameMaps(document: VariablesDocument): void {
  const next = createEmptyNameMaps();
  for (const scope of ['local', 'archive', 'global'] as const) {
    for (const definition of document[scope]) {
      // First definition wins; duplicate names are an editor-side problem.
      if (!next[scope].has(definition.name)) {
        next[scope].set(definition.name, definition.id);
      }
    }
  }
  variableNameMaps = next;
}

/**
 * Resolve a script-facing key to the storage id used by the engine.
 *
 * Unresolved keys pass through untouched, which keeps three things working:
 * scripts that still spell out ids, engine-internal keys that are not project
 * variables (`settings`), and old save data that stored ids. Projects without a
 * variables document end up with empty maps, so every lookup is an identity.
 */
export function resolveVariableKey(scope: VariableKeyScope, key: string): string {
  return variableNameMaps[scope].get(key) ?? key;
}

export async function loadVariablesDocument(): Promise<VariablesDocument | null> {
  const document = await readVariablesDocument();
  if (document) {
    captureVariableNameMaps(document);
  }
  return document;
}

async function readVariablesDocument(): Promise<VariablesDocument | null> {
  let rawText: string;

  try {
    rawText = await executePluginCommand('system', {
      subCommand: 'readFile',
      path: VARIABLES_DATA_ASSET_PATH,
    }) as string;
  } catch {
    return null;
  }

  let rawData: unknown;
  try {
    rawData = JSON.parse(rawText);
  } catch (error) {
    console.error('Failed to parse variable defaults data:', error);
    return null;
  }

  if (!rawData || typeof rawData !== 'object') {
    return {
      local: [],
      archive: [],
      global: [],
    };
  }

  const document = rawData as {
    local?: unknown;
    archive?: unknown;
    global?: unknown;
  };

  return {
    local: normalizeVariableDefinitions(document.local),
    archive: normalizeVariableDefinitions(document.archive),
    global: normalizeVariableDefinitions(document.global),
  };
}

function toVariableRecord(value: unknown): Record<string, unknown> {
  if (value instanceof Map) {
    return Object.fromEntries(value);
  }

  if (!value || typeof value !== 'object' || Array.isArray(value)) {
    return {};
  }

  return value as Record<string, unknown>;
}

async function ensureVariableDefaults(scope: DefaultedVariableScope): Promise<void> {
  const document = await loadVariablesDocument();
  if (!document) {
    return;
  }

  const definitions = document[scope];
  if (definitions.length === 0) {
    return;
  }

  const currentVariables = toVariableRecord(
    await executePluginCommand('scenario',
      scope === 'global'
        ? { subCommand: 'getPermanentVariables' }
        : { subCommand: 'getVariables' },
    ),
  );

  const missingVariables: Record<string, JsonValue> = {};
  for (const definition of definitions) {
    if (!Object.hasOwn(currentVariables, definition.id)) {
      missingVariables[definition.id] = definition.defaultValue;
    }
  }

  if (Object.keys(missingVariables).length === 0) {
    return;
  }

  await executePluginCommand('scenario',
    scope === 'global'
      ? {
          subCommand: 'setPermanentVariables',
          variables: missingVariables,
        }
      : {
          subCommand: 'setVariables',
          variables: missingVariables,
        },
  );

  reportRuntimeDebugVariablesSet(scope, missingVariables);
}

export async function initGlobalVariableDefaults(): Promise<void> {
  await ensureVariableDefaults('global');
}

export async function ensureArchiveVariableDefaults(): Promise<void> {
  await ensureVariableDefaults('archive');
}
