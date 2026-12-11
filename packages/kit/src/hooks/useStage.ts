import { createContext, useContext, useEffect, createElement, useCallback } from 'react';
import { proxy, useSnapshot } from 'valtio';
import { nextLine, setWaiting } from './useScenario';
import type { ZodType } from 'zod';
import { addEventListener, type ResolvedCommandLine, type TextLine } from '../events';
import { executePluginCommand } from '../moyu';

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/** Flow control interface passed to every handler. */
export interface GameControl {
  /** Timed wait — blocks auto-advance. Engine fires scenariowaitingcancelled on timeout or skip. */
  setWaiting(time: number, skippable: boolean): void;
  /** Hold indefinitely, or until a Promise-like object settles. */
  hold(until?: PromiseLike<void>, skippable?: boolean): void;
  /** Manually advance (rarely needed, e.g. `!` tailing). */
  nextLine(): void;
  /** Mark this dispatch cycle as unskippable. If skipping, hold() will stop skip instead of advancing. */
  unskippable(): void;
  /** Record the current runtime snapshot for backlog usage. */
  record(meta: Record<string, any>): string;
}

export interface ScenarioCommandBaseType {
  command: string;
  [key: string]: unknown;
}

/** Command handler function. */
export type CommandHandler<T extends ScenarioCommandBaseType = ScenarioCommandBaseType> = (
  cmd: T,
  control: GameControl,
) => void;

/** Text line handler function. */
export type TextLineHandler = (text: TextLine, control: GameControl) => void;

type AutoBarrierReason = 'hold' | 'wait';

export interface AutoTicketOptions {
  label?: string;
  tailMs?: number;
}

export interface AutoTicketHandle {
  done(): void;
  cancel(): void;
}

interface AutoTicketRecord {
  id: number;
  label?: string;
  tailMs: number;
  doneAt: number | null;
  canceled: boolean;
  barrierId: number | null;
}

interface AutoBarrier {
  id: number;
  reason: AutoBarrierReason;
  collecting: boolean;
  openedAt: number;
  fallbackReadyAt: number;
  tickets: Map<number, AutoTicketRecord>;
  settled: boolean;
}

export interface FastForwardOptions {
  stepLimit?: number;
  timeLimitMs?: number;
  onAbort?: (error: Error) => void;
  warp?: boolean;
}

interface FastForwardRuntime {
  stepLimit: number;
  timeLimitMs: number;
  stepCount: number;
  startedAt: number;
  onAbort?: (error: Error) => void;
  warp: boolean;
}

interface ActiveWaitRecord {
  id: number;
  until: PromiseLike<void>;
  skippable: boolean;
  settled: boolean;
}

// ---------------------------------------------------------------------------
// Skip state — independent valtio proxy (not serialized with game saves)
// ---------------------------------------------------------------------------

const SKIP_INTERVAL_MS = 80;
const DEFAULT_FAST_FORWARD_STEP_LIMIT = 10000;
const DEFAULT_FAST_FORWARD_TIME_LIMIT_MS = 3000;

const autoRuntime = {
  defaultTailMs: 0,
};

/**
 * Reactive skip state.
 *
 * `readOnly` restricts skipping to lines that are already read: the skip chain
 * stops as soon as an unread line is displayed. It is enabled by default and a
 * host can turn it off with `Stage.setSkipReadOnly(false)`.
 */
export const skipState = proxy({ active: false, readOnly: true });

/** Reactive auto state. Actors read via useIsAutoing(). */
export const autoState = proxy({ active: false });

/** Reactive fast-forward state. Actors read via useIsSeeking(). */
export const fastForwardState = proxy({ active: false });

/** Reactive warp state. Handlers use this to suppress live-only behavior during warp. */
export const warpState = proxy({ active: false });

/** Reactively returns whether skip (Ctrl fast-forward) is active. */
export function useIsSkipping(): boolean {
  return useSnapshot(skipState).active;
}

/** Returns whether skipping is currently limited to already-read lines. */
export function isSkipReadOnly(): boolean {
  return skipState.readOnly;
}

/**
 * Toggle whether skipping stops at the first unread line.
 *
 * Lives next to `skipState` instead of a stage instance because the skip state is
 * module-level, exactly like `setDefaultAutoTailMs`.
 */
export function setSkipReadOnly(enabled: boolean): void {
  skipState.readOnly = enabled;
}

/** Reactively returns whether auto mode is active. */
export function useIsAutoing(): boolean {
  return useSnapshot(autoState).active;
}

/** Reactively returns whether any seek (fast-forward or warp) is active. */
export function useIsSeeking(): boolean {
  return useSnapshot(fastForwardState).active;
}

/** Returns the current seek type, or null when no seek is active. */
export function getSeekingType(): 'warp' | 'fast-forward' | null {
  if (warpState.active) return 'warp';
  if (fastForwardState.active) return 'fast-forward';
  return null;
}

/** Set the default tail delay in milliseconds for newly created auto tickets. */
export function setDefaultAutoTailMs(ms: number): void {
  if (!Number.isFinite(ms)) {
    autoRuntime.defaultTailMs = 0;
    return;
  }

  autoRuntime.defaultTailMs = Math.max(0, ms << 0);
}

// ---------------------------------------------------------------------------
// createStage — module-level infrastructure
// ---------------------------------------------------------------------------

export function createStage() {
  // --- registries ---
  let commandSchema: ZodType | null = null;
  const commandHandlers = new Map<string, CommandHandler<any>>();
  const textLineHandlers: TextLineHandler[] = [];
  const skipCallbacks: Array<() => void> = [];
  const interruptCallbacks: Array<() => boolean> = [];
  const skipBlockers: Array<() => boolean> = [];
  const autoBlockers: Array<() => boolean> = [];
  const beforeHandleCommandCallbacks: Array<(upcomingCommand: ResolvedCommandLine) => void> = [];

  // --- registration functions ---

  /** Push `item` to `registry` and return a function that removes it. */
  function addToRegistry<T>(registry: T[], item: T): () => void {
    registry.push(item);
    return () => {
      const idx = registry.indexOf(item);
      if (idx !== -1) registry.splice(idx, 1);
    };
  }

  /**
   * Register command schema.
   * Returns an unregister function.
   */
  function registerCommandSchema<T extends ZodType>(schema: T): () => void {
    if (commandSchema !== null) {
      console.warn('[Stage] Command schema is already registered — overwriting.');
    }
    commandSchema = schema;
    return () => {
      if (commandSchema === schema) {
        commandSchema = null;
      }
    };
  }

  /**
   * Register a command handler for one or more command names.
   * Returns an unregister function.
   */
  function registerCommand<T extends ScenarioCommandBaseType>(
    commands: string | string[],
    handler: CommandHandler<T>,
  ): () => void {
    const names = Array.isArray(commands) ? commands : [commands];
    for (const name of names) {
      if (commandHandlers.has(name)) {
        console.warn(`[Stage] Command handler for "${name}" is already registered — overwriting.`);
      }
      commandHandlers.set(name, handler);
    }
    return () => {
      for (const name of names) {
        if (commandHandlers.get(name) === handler) {
          commandHandlers.delete(name);
        }
      }
    };
  }

  /**
   * Register a text line handler.
   * Returns an unregister function.
   */
  function registerTextLine(handler: TextLineHandler): () => void {
    return addToRegistry(textLineHandlers, handler);
  }

  /**
   * Add a skip callback (called when scenariowaitingcancelled fires).
   * Returns a remove function.
   */
  function addSkipCallback(cb: () => void): () => void {
    return addToRegistry(skipCallbacks, cb);
  }

  /**
   * Add an interrupt callback (called on user click, in order).
   * Return `true` from the callback to consume the click.
   * Returns a remove function.
   */
  function addInterruptCallback(cb: () => boolean): () => void {
    return addToRegistry(interruptCallbacks, cb);
  }

  /**
   * Try to interrupt: iterate through interrupt callbacks until one returns true.
   * Returns true if a callback consumed the event.
   */
  function tryInterrupt(): boolean {
    if (tryFinishActiveWait()) {
      return true;
    }

    for (const cb of interruptCallbacks) {
      try {
        if (cb()) return true;
      } catch (err) {
        console.error('Error in interrupt callback:', err);
      }
    }
    return false;
  }

  // --- skip blocker ---

  /**
   * Add a skip blocker callback. Return `true` from the callback to block skipping.
   * Returns a remove function.
   */
  function addSkipBlocker(cb: () => boolean): () => void {
    return addToRegistry(skipBlockers, cb);
  }

  /** Returns true if any registered skip blocker is active. */
  function isAnyBlockerActive(): boolean {
    for (const cb of skipBlockers) {
      try {
        if (cb()) return true;
      } catch (err) {
        console.error('Error in skip blocker callback:', err);
      }
    }
    return false;
  }

  /**
   * Add an auto blocker callback. Return `true` from the callback to block auto mode.
   * Returns a remove function.
   */
  function addAutoBlocker(cb: () => boolean): () => void {
    return addToRegistry(autoBlockers, cb);
  }

  /** Returns true if any registered auto blocker is active. */
  function isAnyAutoBlockerActive(): boolean {
    for (const cb of autoBlockers) {
      try {
        if (cb()) return true;
      } catch (err) {
        console.error('Error in auto blocker callback:', err);
      }
    }
    return false;
  }

  /** Add a callback to be invoked before handling each command. */
  function addBeforeHandleCommandCallback(cb: (upcomingCommand: ResolvedCommandLine) => void): () => void {
    return addToRegistry(beforeHandleCommandCallbacks, cb);
  }

  // --- skip (Ctrl fast-forward) management ---

  let _skipTimer: ReturnType<typeof setTimeout> | null = null;
  let _autoTimer: ReturnType<typeof setTimeout> | null = null;
  let _autoBarrier: AutoBarrier | null = null;
  let _autoResumeTimer: ReturnType<typeof setTimeout> | null = null;
  let _autoCollectFrame: number | null = null;
  let _autoBarrierSeq = 0;
  let _autoTicketSeq = 0;
  const _pendingAutoTickets = new Map<number, AutoTicketRecord>();
  let _fastForwardRuntime: FastForwardRuntime | null = null;
  // Read state of the most recently displayed line, `undefined` when unknown.
  let _lastTextWasRead: boolean | undefined;
  let _activeWait: ActiveWaitRecord | null = null;
  let _activeWaitSeq = 0;
  let _managedAdvanceInFlight = false;
  let _managedAdvancePending = false;

  function resetManagedAdvanceState() {
    _managedAdvanceInFlight = false;
    _managedAdvancePending = false;
  }

  function clearFastForwardRuntime() {
    _fastForwardRuntime = null;
    resetManagedAdvanceState();
  }

  function stopFastForwardInternal() {
    fastForwardState.active = false;
    warpState.active = false;
    clearFastForwardRuntime();
  }

  function abortFastForward(error: Error) {
    const runtime = _fastForwardRuntime;
    stopFastForwardInternal();

    if (!runtime?.onAbort) {
      return;
    }

    try {
      runtime.onAbort(error);
    } catch (abortError) {
      console.error('Error in fast-forward abort callback:', abortError);
    }
  }

  function canAdvanceFastForward() {
    if (!fastForwardState.active || _fastForwardRuntime === null) {
      return true;
    }

    const elapsedMs = Date.now() - _fastForwardRuntime.startedAt;
    if (elapsedMs > _fastForwardRuntime.timeLimitMs) {
      abortFastForward(new Error(`Fast forward exceeded time limit (${_fastForwardRuntime.timeLimitMs}ms)`));
      return false;
    }

    _fastForwardRuntime.stepCount += 1;
    if (_fastForwardRuntime.stepCount > _fastForwardRuntime.stepLimit) {
      abortFastForward(new Error(`Fast forward exceeded step limit (${_fastForwardRuntime.stepLimit})`));
      return false;
    }

    return true;
  }

  function normalizeAdvanceError(error: unknown): Error {
    return error instanceof Error ? error : new Error(String(error));
  }

  function isManagedAdvanceActive() {
    return fastForwardState.active || skipState.active || autoState.active;
  }

  function canScheduleManagedAdvance() {
    if (fastForwardState.active) {
      return canAdvanceFastForward();
    }

    return true;
  }

  function handleManagedAdvanceError(error: unknown) {
    console.error('Failed to advance scenario:', error);

    if (fastForwardState.active) {
      abortFastForward(normalizeAdvanceError(error));
    }
  }

  function scheduleManagedAdvance() {
    if (!isManagedAdvanceActive()) {
      _managedAdvancePending = false;
      return;
    }

    if (_managedAdvanceInFlight) {
      _managedAdvancePending = true;
      return;
    }

    if (!canScheduleManagedAdvance()) {
      _managedAdvancePending = false;
      return;
    }

    _managedAdvanceInFlight = true;
    _managedAdvancePending = false;

    void Promise.resolve(nextLine())
      .catch(handleManagedAdvanceError)
      .finally(() => {
        _managedAdvanceInFlight = false;

        if (!isManagedAdvanceActive()) {
          _managedAdvancePending = false;
          return;
        }

        if (_managedAdvancePending) {
          scheduleManagedAdvance();
        }
      });
  }

  function requestNextLine() {
    if (_activeWait !== null) {
      return;
    }

    if (isManagedAdvanceActive()) {
      scheduleManagedAdvance();
      return;
    }

    void Promise.resolve(nextLine()).catch(handleManagedAdvanceError);
  }

  function invalidateActiveWait() {
    if (_activeWait === null) {
      return;
    }

    _activeWait.settled = true;
    _activeWait = null;
  }

  function settleActiveWait(wait: ActiveWaitRecord, error?: unknown) {
    if (_activeWait !== wait || wait.settled) {
      return;
    }

    wait.settled = true;
    _activeWait = null;

    if (error !== undefined) {
      console.error(`[Stage] Promise hold ${wait.id} rejected:`, error);
    }

    requestNextLine();
  }

  function tryFinishActiveWait(): boolean {
    const wait = _activeWait;
    if (wait === null || !wait.skippable || wait.settled) {
      return false;
    }

    const finish = (wait.until as PromiseLike<void> & { finish?: unknown }).finish;
    if (typeof finish === 'function') {
      try {
        finish.call(wait.until);
      } catch (error) {
        console.error(`[Stage] Failed to finish Promise hold ${wait.id}:`, error);
      }
    } else {
      console.warn(
        `[Stage] Skipping Promise hold ${wait.id} without finish(); the underlying operation may continue.`,
      );
    }

    settleActiveWait(wait);
    return true;
  }

  function clearAutoResumeTimer() {
    if (_autoResumeTimer !== null) {
      clearTimeout(_autoResumeTimer);
      _autoResumeTimer = null;
    }
  }

  function clearAutoCollectFrame() {
    if (_autoCollectFrame !== null) {
      cancelAnimationFrame(_autoCollectFrame);
      _autoCollectFrame = null;
    }
  }

  function clearAutoBarrier() {
    clearAutoCollectFrame();
    clearAutoResumeTimer();
    _autoBarrier = null;
  }

  function clearPendingAutoTickets() {
    _pendingAutoTickets.clear();
  }

  function getActiveAutoBarrier(barrierId: number): AutoBarrier | null {
    if (_autoBarrier === null || _autoBarrier.id !== barrierId) {
      return null;
    }

    return _autoBarrier;
  }

  function scheduleAutoResume(barrierId: number, delayMs: number) {
    clearAutoResumeTimer();

    const safeDelayMs = Number.isFinite(delayMs) ? Math.max(0, delayMs) : 0;

    _autoResumeTimer = setTimeout(() => {
      _autoResumeTimer = null;

      if (!autoState.active) return;
      if (_autoBarrier === null || _autoBarrier.id !== barrierId) return;

      _autoBarrier = null;
      requestNextLine();
    }, safeDelayMs);
  }

  function trySettleAutoBarrier(barrier: AutoBarrier) {
    if (barrier.collecting || barrier.settled) return;

    const activeTickets = [...barrier.tickets.values()].filter((ticket) => !ticket.canceled);
    const hasPending = activeTickets.some((ticket) => ticket.doneAt === null);
    if (hasPending) return;

    const latestTicketReadyAt = activeTickets.reduce((maxReadyAt, ticket) => {
      const ticketReadyAt = (ticket.doneAt ?? barrier.openedAt) + ticket.tailMs;
      return Math.max(maxReadyAt, ticketReadyAt);
    }, barrier.fallbackReadyAt);

    barrier.settled = true;
    scheduleAutoResume(barrier.id, latestTicketReadyAt - Date.now());
  }

  function closeAutoCollection(barrierId: number) {
    const barrier = getActiveAutoBarrier(barrierId);
    if (barrier === null || barrier.settled) return;

    barrier.collecting = false;
    trySettleAutoBarrier(barrier);
  }

  function scheduleAutoCollectionClose(barrierId: number) {
    queueMicrotask(() => {
      const barrier = getActiveAutoBarrier(barrierId);
      if (barrier === null || barrier.settled) return;

      _autoCollectFrame = requestAnimationFrame(() => {
        _autoCollectFrame = null;
        closeAutoCollection(barrierId);
      });
    });
  }

  function markAutoTicketDone(ticket: AutoTicketRecord) {
    if (ticket.canceled || ticket.doneAt !== null) return;

    ticket.doneAt = Date.now();

    if (ticket.barrierId === null) return;

    const barrier = getActiveAutoBarrier(ticket.barrierId);
    if (barrier === null || barrier.settled) return;

    trySettleAutoBarrier(barrier);
  }

  function cancelAutoTicket(ticket: AutoTicketRecord) {
    if (ticket.canceled) return;

    ticket.canceled = true;

    if (ticket.barrierId === null) {
      _pendingAutoTickets.delete(ticket.id);
      return;
    }

    const barrier = getActiveAutoBarrier(ticket.barrierId);
    if (barrier === null || barrier.settled) return;

    trySettleAutoBarrier(barrier);
  }

  function createAutoTicketHandle(ticket: AutoTicketRecord): AutoTicketHandle {
    return {
      done() {
        markAutoTicketDone(ticket);
      },
      cancel() {
        cancelAutoTicket(ticket);
      },
    };
  }

  function schedulePendingAutoTicketExpiry(ticketId: number) {
    queueMicrotask(() => {
      requestAnimationFrame(() => {
        _pendingAutoTickets.delete(ticketId);
      });
    });
  }

  function createPendingAutoTicket(options?: AutoTicketOptions): AutoTicketHandle {
    const ticketId = ++_autoTicketSeq;
    const ticket: AutoTicketRecord = {
      id: ticketId,
      label: options?.label,
      tailMs: options?.tailMs ?? autoRuntime.defaultTailMs,
      doneAt: null,
      canceled: false,
      barrierId: null,
    };

    _pendingAutoTickets.set(ticketId, ticket);
    schedulePendingAutoTicketExpiry(ticketId);

    return createAutoTicketHandle(ticket);
  }

  function adoptPendingAutoTickets(barrier: AutoBarrier) {
    for (const [ticketId, ticket] of _pendingAutoTickets) {
      _pendingAutoTickets.delete(ticketId);

      if (ticket.canceled) continue;

      ticket.barrierId = barrier.id;
      barrier.tickets.set(ticketId, ticket);
    }
  }

  function openAutoBarrier(reason: AutoBarrierReason, fallbackMs: number) {
    const safeFallbackMs = Number.isFinite(fallbackMs) ? Math.max(0, fallbackMs) : 0;

    clearAutoBarrier();

    _autoBarrier = {
      id: ++_autoBarrierSeq,
      reason,
      collecting: true,
      openedAt: Date.now(),
      fallbackReadyAt: Date.now() + safeFallbackMs,
      tickets: new Map(),
      settled: false,
    };

    adoptPendingAutoTickets(_autoBarrier);

    scheduleAutoCollectionClose(_autoBarrier.id);
  }

  function issueAutoTicket(options?: AutoTicketOptions): AutoTicketHandle | null {
    if (!autoState.active) {
      return null;
    }

    if (_autoBarrier === null) {
      return createPendingAutoTicket(options);
    }

    if (!_autoBarrier.collecting || _autoBarrier.settled) {
      return null;
    }

    const ticketId = ++_autoTicketSeq;
    const ticket: AutoTicketRecord = {
      id: ticketId,
      label: options?.label,
      tailMs: options?.tailMs ?? autoRuntime.defaultTailMs,
      doneAt: null,
      canceled: false,
      barrierId: _autoBarrier.id,
    };

    _autoBarrier.tickets.set(ticketId, ticket);

    return createAutoTicketHandle(ticket);
  }

  /** Schedule a delayed nextLine() call for the auto. */
  function scheduleAutoNextLine() {
    if (_autoTimer !== null) clearTimeout(_autoTimer);
    _autoTimer = setTimeout(() => {
      _autoTimer = null;
      if (!autoState.active) return;
      if (isAnyAutoBlockerActive()) {
        stopAuto();
        return;
      }
      if (_autoBarrier === null) {
        requestNextLine();
      }
    }, autoRuntime.defaultTailMs);
  }

  /** Schedule a delayed nextLine() call for the skip chain. */
  function scheduleSkipNextLine() {
    if (_skipTimer !== null) clearTimeout(_skipTimer);
    _skipTimer = setTimeout(() => {
      _skipTimer = null;
      if (skipState.active) requestNextLine();
    }, SKIP_INTERVAL_MS);
  }

  /** Enter skip mode. Called when Ctrl is pressed. */
  function startSkip() {
    if (skipState.active) return;
    if (fastForwardState.active) return;
    if (isAnyBlockerActive()) return;
    // In read-only mode an unread line must be read before skipping may start.
    if (skipState.readOnly && _lastTextWasRead === false) return;
    skipState.active = true;
    invokeSkipCallbacks(); // finish current animations
    const activeWait = _activeWait;
    tryInterrupt(); // finish the current Promise hold or printing
    if (activeWait !== null && activeWait !== _activeWait) {
      return;
    }
    scheduleSkipNextLine(); // kick off the chain
  }

  /** Exit skip mode. Called when Ctrl is released, window blurs, or Stage unmounts. */
  function stopSkip() {
    stopSkipInternal(true);
  }

  /**
   * Leave skip mode.
   *
   * `advance` requests one more line so the engine continues normally when the
   * chain is interrupted from outside (key release, blur). It must be false when
   * skip stops because the current line is unread: that line still has to play.
   */
  function stopSkipInternal(advance: boolean) {
    skipState.active = false;
    if (_skipTimer !== null) {
      clearTimeout(_skipTimer);
      _skipTimer = null;
      if (advance) {
        requestNextLine();
      }
    }
  }

  function isSkipping(): boolean {
    return skipState.active;
  }

  function startAuto() {
    if (autoState.active) return;
    if (fastForwardState.active) return;
    if (isAnyAutoBlockerActive()) return;
    autoState.active = true;
    if (_activeWait !== null) return;
    tryInterrupt(); // finish current printing
    scheduleAutoNextLine(); // kick off the chain
  }

  function stopAuto() {
    autoState.active = false;
    if (_autoTimer !== null) {
      clearTimeout(_autoTimer);
      _autoTimer = null;
    }
    clearAutoBarrier();
    clearPendingAutoTickets();
  }

  function isAutoing(): boolean {
    return autoState.active;
  }

  function startFastForward(options?: FastForwardOptions) {
    if (fastForwardState.active) return;

    resetRuntimeState();
    _fastForwardRuntime = {
      stepLimit: Math.max(1, options?.stepLimit ?? DEFAULT_FAST_FORWARD_STEP_LIMIT),
      timeLimitMs: Math.max(1, options?.timeLimitMs ?? DEFAULT_FAST_FORWARD_TIME_LIMIT_MS),
      stepCount: 0,
      startedAt: Date.now(),
      onAbort: options?.onAbort,
      warp: options?.warp === true,
    };
    fastForwardState.active = true;
    warpState.active = _fastForwardRuntime.warp;
  }

  function stopFastForward() {
    stopFastForwardInternal();
  }

  function isFastForwarding(): boolean {
    return fastForwardState.active;
  }

  function resetRuntimeState() {
    invalidateActiveWait();
    skipState.active = false;
    autoState.active = false;
    fastForwardState.active = false;
    warpState.active = false;
    clearFastForwardRuntime();

    if (_skipTimer !== null) {
      clearTimeout(_skipTimer);
      _skipTimer = null;
    }

    if (_autoTimer !== null) {
      clearTimeout(_autoTimer);
      _autoTimer = null;
    }

    clearAutoBarrier();
    clearPendingAutoTickets();
  }

  // --- internal helpers ---

  /** Build a one-shot GameControl for a single dispatch cycle. */
  function buildControl(): { control: GameControl; wasHandled: () => boolean } {
    const warpActive = warpState.active;
    let handled = warpActive;
    let unskippableFlag = false;
    const inertRecordId = '__warp__';

    const control: GameControl = {
      setWaiting(time: number, skippable: boolean) {
        handled = true;
        if (warpActive) {
          return;
        }
        if (fastForwardState.active) {
          requestNextLine();
          return;
        }
        if (skipState.active) {
          // Skip mode: finish residual animations and continue the chain
          invokeSkipCallbacks();
          scheduleSkipNextLine();
        } else if (autoState.active) {
          if (isAnyAutoBlockerActive()) {
            stopAuto();
            setWaiting(time, skippable);
          } else {
            openAutoBarrier('wait', time);
          }
        } else {
          setWaiting(time, skippable);
        }
      },
      hold(until, skippable = false) {
        handled = true;
        if (warpActive) {
          return;
        }
        if (fastForwardState.active) {
          requestNextLine();
          return;
        }
        if (until !== undefined) {
          invalidateActiveWait();
          const wait: ActiveWaitRecord = {
            id: ++_activeWaitSeq,
            until,
            skippable,
            settled: false,
          };
          _activeWait = wait;
          void Promise.resolve(until).then(
            () => settleActiveWait(wait),
            (error) => settleActiveWait(wait, error),
          );

          if (skipState.active) {
            tryFinishActiveWait();
          }
          return;
        }
        if (skipState.active && !unskippableFlag) {
          if (isAnyBlockerActive()) {
            stopSkip();
          } else {
            scheduleSkipNextLine();
          }
        } else if (skipState.active && unskippableFlag) {
          stopSkip();
        } else if (autoState.active) {
          if (isAnyAutoBlockerActive()) {
            stopAuto();
          } else {
            openAutoBarrier('hold', 0);
          }
        }
        // When not skipping: do nothing (normal hold behavior)
      },
      nextLine() {
        handled = true;
        if (warpActive) {
          return;
        }
        requestNextLine();
      },
      unskippable() {
        if (warpActive) {
          return;
        }
        unskippableFlag = true;
      },
      record(meta: Record<string, any>) {
        if (warpActive) {
          return inertRecordId;
        }

        const result = executePluginCommand('scenario', {
          subCommand: 'record',
          meta,
        });

        if (result && typeof (result as PromiseLike<string>).then === 'function') {
          throw new Error('Scenario record command unexpectedly returned a Promise');
        }

        return result as string;
      },
    };
    return { control, wasHandled: () => handled };
  }

  // Transform actual command object to a more convenient format
  function transformCommand(command: ResolvedCommandLine) {
    if (commandSchema === null) {
      throw new Error('No command schema registered in Stage');
    }

    const parsed = commandSchema.safeParse({
      command: command.command,
      ...Object.fromEntries(command.arguments.map((arg) => [arg.name, arg.value])),
    });

    if (!parsed.success) {
      throw new Error(`Invalid command: ${command.command} with arguments ${JSON.stringify(command.arguments)}`);
    }

    return parsed.data as ScenarioCommandBaseType;
  }

  /** Dispatch a scenariocommandline event. */
  function dispatchCommand(e: ResolvedCommandLine) {
    invalidateActiveWait();
    for (const cb of beforeHandleCommandCallbacks) {
      try {
        cb(e);
      } catch (err) {
        console.error('Error in beforeHandleCommand callback:', err);
      }
    }

    let cmd: ScenarioCommandBaseType;
    try {
      cmd = transformCommand(e);
    } catch (err) {
      console.error('Failed to transform scenario command:', err);
      requestNextLine();
      return;
    }

    const handler = commandHandlers.get(cmd.command);
    if (!handler) {
      console.warn(`[Stage] No handler registered for command "${cmd.command}". Auto-advancing.`);
      requestNextLine();
      return;
    }

    const { control, wasHandled } = buildControl();
    handler(cmd, control);

    // Default: auto-advance if handler didn't explicitly control flow
    if (!wasHandled()) {
      requestNextLine();
    }
  }

  /** Dispatch a scenariotext event. */
  function dispatchTextLine(e: TextLine) {
    _lastTextWasRead = e.wasRead;

    // Read-only skipping ends at the first unread line, which then plays out
    // normally instead of being skipped. No extra advance is requested here,
    // otherwise the unread line itself would be skipped.
    if (skipState.active && skipState.readOnly && e.wasRead === false) {
      stopSkipInternal(false);
    }

    invalidateActiveWait();
    const { control, wasHandled } = buildControl();
    for (const handler of textLineHandlers) {
      handler(e, control);
    }

    if (!wasHandled()) {
      requestNextLine();
    }
  }

  /** Invoke all skip callbacks. */
  function invokeSkipCallbacks() {
    for (const cb of skipCallbacks) {
      try {
        cb();
      } catch (err) {
        console.error('Error in skip callback:', err);
      }
    }
  }

  // --- bind engine events (called inside StageContextProvider's useEffect) ---

  function bindEvents(): () => void {
    const cleanups = [
      addEventListener('scenariocommandline', (e: ResolvedCommandLine) => {
        dispatchCommand(e);
      }),
      addEventListener('scenariotext', (e: TextLine) => {
        dispatchTextLine(e);
      }),
      addEventListener('scenariowaiting', () => {
        console.log('still waiting...');
      }),
      addEventListener('scenariowaitingcancelled', () => {
        invokeSkipCallbacks();
      }),
    ];
    return () => {
      resetRuntimeState();
      for (const cleanup of cleanups) cleanup();
    };
  }

  return {
    registerCommandSchema,
    registerCommand,
    registerTextLine,
    addSkipCallback,
    addInterruptCallback,
    addSkipBlocker,
    addAutoBlocker,
    addBeforeHandleCommandCallback,
    issueAutoTicket,
    tryInterrupt,
    startSkip,
    stopSkip,
    isSkipping,
    startAuto,
    stopAuto,
    isAutoing,
    setDefaultAutoTailMs,
    startFastForward,
    stopFastForward,
    isFastForwarding,
    getSeekingType,
    resetRuntimeState,
    bindEvents,
  };
}

// ---------------------------------------------------------------------------
// Singleton stage instance & React Context
// ---------------------------------------------------------------------------

export type StageInstance = ReturnType<typeof createStage>;

const StageContext = createContext<StageInstance | null>(null);

/** Access the stage instance from within StageContextProvider. */
export function useStageContext(): StageInstance {
  const ctx = useContext(StageContext);
  if (!ctx) throw new Error('useStageContext must be used within StageContextProvider');
  return ctx;
}

// ---------------------------------------------------------------------------
// StageContextProvider — binds engine events within React lifecycle
// ---------------------------------------------------------------------------

export function StageContextProvider({ stage, children }: { stage: StageInstance; children: React.ReactNode }) {
  // Bind engine events on mount, unbind on unmount
  useEffect(() => {
    return stage.bindEvents();
  }, [stage]);

  return createElement(StageContext.Provider, { value: stage }, children);
}

// ---------------------------------------------------------------------------
// Actor hooks — register skip / interrupt callbacks
// ---------------------------------------------------------------------------

/**
 * Register a skip callback that fires when scenariowaitingcancelled is received.
 * Automatically removed on unmount.
 */
export function useSkipCallback(callback: () => void) {
  const stage = useStageContext();
  useEffect(() => {
    return stage.addSkipCallback(callback);
  }, [stage, callback]);
}

/**
 * Register an interrupt callback for user click handling.
 * Return `true` from the callback to consume the click.
 * Automatically removed on unmount.
 */
export function useInterruptCallback(callback: () => boolean) {
  const stage = useStageContext();
  useEffect(() => {
    return stage.addInterruptCallback(callback);
  }, [stage, callback]);
}

/**
 * Register a skip blocker callback. Return `true` to block skipping.
 * When any blocker is active, skip mode cannot start or will be stopped.
 * Automatically removed on unmount.
 *
 * NOTE: `callback` must be a stable reference (wrap with `useCallback`).
 */
export function useSkipBlocker(callback: () => boolean) {
  const stage = useStageContext();
  useEffect(() => {
    return stage.addSkipBlocker(callback);
  }, [stage, callback]);
}

/**
 * Register an auto blocker callback. Return `true` to block auto mode.
 * Automatically removed on unmount.
 *
 * NOTE: `callback` must be a stable reference (wrap with `useCallback`).
 */
export function useAutoBlocker(callback: () => boolean) {
  const stage = useStageContext();
  useEffect(() => {
    return stage.addAutoBlocker(callback);
  }, [stage, callback]);
}

/**
 * Get a function that issues an auto ticket for the current active barrier.
 * Returns `null` when auto is inactive or the collection window has closed.
 */
export function useAutoTicket() {
  const stage = useStageContext();
  return useCallback(
    (options?: AutoTicketOptions) => {
      return stage.issueAutoTicket(options);
    },
    [stage],
  );
}

/**
 * Register a callback to be invoked before handling each command.
 * The callback receives the upcoming command object, allowing conditional logic.
 * Automatically removed on unmount.
 */
export function useBeforeHandleCommandCallback(callback: (upcomingCommand: ResolvedCommandLine) => void) {
  const stage = useStageContext();
  useEffect(() => {
    return stage.addBeforeHandleCommandCallback(callback);
  }, [stage, callback]);
}
