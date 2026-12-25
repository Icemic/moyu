use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::ptr::null_mut;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use moyu_pal::config::get_engine_config;
use moyu_pal::dir::entry_dir;
use quickjs_rusty::serde::to_js;
use quickjs_rusty::{
    Arguments, Context, ExecutionError, JSContext, JsFunction, OwnedJsPromise, OwnedJsValue,
    RawJSValue,
};
use std::sync::Mutex;
use tokio::sync::oneshot::{Receiver, Sender};

use crate::console::log_handler;
use crate::module::{module_loader, module_normalize};
use crate::ops::{inject_scripts, register_ops};

static mut TIMER_ID: i32 = 0;
static PROMISE_ID_COUNTER: AtomicU64 = AtomicU64::new(1);

thread_local! {
    static IS_VM_THREAD: Cell<bool> = Cell::new(false);
}

/// Promise resolution task
#[derive(Debug)]
pub enum PromiseTask {
    Resolve { id: u64, value: OwnedJsValue },
    Reject { id: u64, error: String },
}

/// Promise Resolvers registry entry
#[derive(Debug)]
pub struct PromiseResolvers {
    resolve: JsFunction,
    reject: JsFunction,
}

pub struct QuickVM {
    context: Context,
    /// emited timer ids to be executed in the next tick
    timer_tasks: Arc<Mutex<Vec<Rc<TimerTask>>>>,
    call_tasks: Arc<Mutex<VecDeque<(String, Vec<OwnedJsValue>, Sender<()>)>>>,
    async_tasks: Arc<Mutex<VecDeque<Box<dyn FnOnce(&Self) + Send>>>>,
    /// Promise resolvers registry - only accessed in QuickJS thread
    promise_resolvers: Arc<Mutex<HashMap<u64, PromiseResolvers>>>,
    /// Promise resolution task queue
    promise_tasks: Arc<Mutex<VecDeque<PromiseTask>>>,
    wake_pending: Arc<AtomicBool>,
    to_be_closed: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TimerTask {
    kind: TimerTaskKind,
    timer_id: i32,
    duration: i32,
    deadline: Instant,
    callback: JsFunction,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TimerTaskKind {
    Timeout,
    Interval,
}

impl Default for QuickVM {
    fn default() -> Self {
        Self::new()
    }
}

impl QuickVM {
    pub fn new() -> Self {
        // Mark current thread as VM thread
        IS_VM_THREAD.with(|flag| flag.set(true));

        let context = Context::builder()
            .console(log_handler)
            .build()
            .expect("Failed to create QuickJS context");

        context.set_module_loader(
            Box::new(module_loader),
            Some(Box::new(module_normalize)),
            null_mut(),
        );

        // Default is 1MB. Debug builds have unoptimized QuickJS C frames
        // that are significantly larger, so complex JS (e.g. react-spring
        // color string interpolation) can exhaust the budget.
        context.set_max_stack_size(4 * 1024 * 1024);
        context.update_stack_top();

        context
            .set_host_promise_rejection_tracker(Some(host_promise_rejection_tracker), null_mut());

        context
            .global()
            .unwrap()
            .set_property("window", context.global().unwrap().into_value())
            .unwrap();

        context
            .global()
            .unwrap()
            .set_property("self", context.global().unwrap().into_value())
            .unwrap();

        context
            .global()
            .unwrap()
            .set_property(
                "__moyu_base_url",
                to_js(unsafe { context.context_raw() }, &entry_dir().to_string()).unwrap(),
            )
            .unwrap();

        context
            .global()
            .unwrap()
            .set_property(
                "__moyu_native",
                to_js(unsafe { context.context_raw() }, &true).unwrap(),
            )
            .unwrap();

        inject_scripts(&context);
        register_ops(&context);

        let timer_tasks = Arc::new(Mutex::new(Vec::new()));
        let wake_pending = Arc::new(AtomicBool::new(false));

        {
            let timer_tasks = timer_tasks.clone();
            let wake_pending = wake_pending.clone();
            context
                .add_callback("setTimeout", move |callback: JsFunction, duration: i32| {
                    let timer_id = unsafe {
                        TIMER_ID += 1;
                        TIMER_ID
                    };

                    let delay = Duration::from_millis(duration.max(0) as u64);
                    let deadline = Instant::now() + delay;

                    let task = Rc::new(TimerTask {
                        kind: TimerTaskKind::Timeout,
                        timer_id,
                        duration,
                        deadline,
                        callback,
                    });

                    timer_tasks.lock().unwrap().push(task);

                    // Wake the host event loop so WaitUntil incorporates the new deadline.
                    if !wake_pending.swap(true, Ordering::Relaxed) {
                        crate::invoke_vm_wake_hook();
                    }

                    timer_id
                })
                .unwrap();
        }

        {
            let timer_tasks = timer_tasks.clone();
            let wake_pending = wake_pending.clone();
            context
                .add_callback("setInterval", move |callback: JsFunction, duration: i32| {
                    let timer_id = unsafe {
                        TIMER_ID += 1;
                        TIMER_ID
                    };

                    let delay = Duration::from_millis(duration.max(0) as u64);
                    let deadline = Instant::now() + delay;

                    let task = Rc::new(TimerTask {
                        kind: TimerTaskKind::Interval,
                        timer_id,
                        duration,
                        deadline,
                        callback,
                    });

                    timer_tasks.lock().unwrap().push(task);

                    // Wake the host event loop so WaitUntil incorporates the new deadline.
                    if !wake_pending.swap(true, Ordering::Relaxed) {
                        crate::invoke_vm_wake_hook();
                    }

                    timer_id
                })
                .unwrap();
        }

        {
            let timer_tasks = timer_tasks.clone();
            let clear_timer = move |args: Arguments| {
                let args = args.into_vec();
                if args.is_empty() {
                    return;
                }

                // Do not panic if the argument is not a number
                // On MDN, https://developer.mozilla.org/en-US/docs/Web/API/clearTimeout
                // "Passing an invalid ID to clearTimeout() silently does nothing; no exception is thrown. "
                if let Ok(timer_id) = i32::try_from(args.first().cloned().unwrap()) {
                    let mut timer_tasks = timer_tasks.lock().unwrap();
                    if let Some(index) = timer_tasks
                        .iter()
                        .position(|task| task.timer_id == timer_id)
                    {
                        timer_tasks.remove(index);
                    }
                }
            };

            // clearInterval is in fact the same as clearTimeout
            context
                .add_callback("clearTimeout", clear_timer.clone())
                .unwrap();
            context.add_callback("clearInterval", clear_timer).unwrap();
        }

        Self {
            context,
            timer_tasks,
            call_tasks: Arc::new(Mutex::new(VecDeque::new())),
            async_tasks: Arc::new(Mutex::new(VecDeque::new())),
            promise_resolvers: Arc::new(Mutex::new(HashMap::new())),
            promise_tasks: Arc::new(Mutex::new(VecDeque::new())),
            wake_pending,
            to_be_closed: false,
        }
    }

    /// Get the context of the vm, make sure to lock the vm before calling this function.
    ///
    /// This function must be called in the same thread where the vm is created.
    #[inline]
    pub fn context(&self) -> &Context {
        &self.context
    }

    /// Execute a function in the context of the vm and in quickjs thread.
    pub fn on_vm_thread(&self, f: impl FnOnce(&Self) + Send + 'static) {
        self.async_tasks.lock().unwrap().push_back(Box::new(f));

        if !self.wake_pending.swap(true, Ordering::Relaxed) {
            crate::invoke_vm_wake_hook();
        }
    }

    /// Check if in VM thread
    #[inline(always)]
    pub fn is_vm_thread(&self) -> bool {
        IS_VM_THREAD.with(|flag| flag.get())
    }

    ///
    /// Call a function directly instead of pushing it to the task queue.
    ///
    /// This function must be called in the same thread where the vm is created.
    pub fn call_function_direct(
        &self,
        name: &str,
        args: Vec<OwnedJsValue>,
    ) -> Result<OwnedJsValue, ExecutionError> {
        self.context().call_function(name, args)
    }

    pub fn call_function(&self, name: &str, args: Vec<OwnedJsValue>) -> Receiver<()> {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        self.call_tasks
            .lock()
            .unwrap()
            .push_back((name.to_string(), args, sender));

        receiver
    }

    /// Generate new Promise ID
    fn generate_promise_id() -> u64 {
        use std::sync::atomic::Ordering;
        PROMISE_ID_COUNTER.fetch_add(1, Ordering::SeqCst)
    }

    /// Register Promise resolvers (only called in QuickJS thread)
    fn register_promise_resolvers(&self, id: u64, resolve: JsFunction, reject: JsFunction) {
        let resolvers = PromiseResolvers { resolve, reject };
        self.promise_resolvers.lock().unwrap().insert(id, resolvers);
    }

    /// Safely reject Promise from async tasks
    fn reject_promise(&self, id: u64, error: String) {
        let task = PromiseTask::Reject { id, error };
        self.promise_tasks.lock().unwrap().push_back(task);
    }

    /// Resolve Promise with an already created JS value (called in QuickJS thread)
    fn resolve_promise_with_value(&self, id: u64, js_value: OwnedJsValue) {
        let task = PromiseTask::Resolve {
            id,
            value: js_value,
        };
        self.promise_tasks.lock().unwrap().push_back(task);
    }

    /// Create Promise with automatic thread mode selection
    /// VM thread: immediate synchronous creation (zero overhead)
    /// Cross-thread: queued creation via on_vm_thread (thread-safe)
    pub fn create_promise<F, V>(&self, future: F) -> anyhow::Result<OwnedJsValue>
    where
        F: core::future::Future<Output = Result<V, anyhow::Error>> + Send + 'static,
        V: serde::Serialize + Send + 'static,
    {
        let promise_id = Self::generate_promise_id();

        let promise = if self.is_vm_thread() {
            let (promise, resolve, reject) = OwnedJsPromise::with_resolvers(self.context())?;
            self.register_promise_resolvers(promise_id, resolve, reject);
            promise.into_value()
        } else {
            let (sender, receiver) = std::sync::mpsc::sync_channel(1);

            self.on_vm_thread(move |vm_ref| {
                match OwnedJsPromise::with_resolvers(vm_ref.context()) {
                    Ok((promise, resolve, reject)) => {
                        vm_ref.register_promise_resolvers(promise_id, resolve, reject);
                        let _ = sender.send(Ok(promise.into_value()));
                    }
                    Err(e) => {
                        let _ = sender.send(Err(e));
                    }
                }
            });

            receiver
                .recv()
                .map_err(|_| anyhow::anyhow!("Failed to receive Promise from VM thread"))?
                .map_err(|e| anyhow::anyhow!("Failed to create Promise: {:?}", e))?
        };

        moyu_pal::task::get_runtime_handle().spawn(async move {
            match future.await {
                Ok(value) => {
                    if let Some(vm) = crate::try_get_vm() {
                        vm.on_vm_thread(move |vm_ref| {
                            // Use serde to properly serialize the value in QuickJS thread
                            match quickjs_rusty::serde::to_js(
                                unsafe { vm_ref.context().context_raw() },
                                &value,
                            ) {
                                Ok(js_value) => {
                                    vm_ref.resolve_promise_with_value(promise_id, js_value);
                                }
                                Err(e) => {
                                    vm_ref.reject_promise(
                                        promise_id,
                                        format!("Serialization error: {:?}", e),
                                    );
                                }
                            }
                        });
                    }
                }
                Err(err) => {
                    if let Some(vm) = crate::try_get_vm() {
                        let msg = err.to_string();
                        vm.on_vm_thread(move |vm_ref| {
                            vm_ref.reject_promise(promise_id, msg);
                        });
                    }
                }
            }
        });

        Ok(promise)
    }

    /// Process all pending Promise tasks (only called in QuickJS thread)
    fn process_promise_tasks(&self) {
        loop {
            let task = {
                let mut promise_tasks = self.promise_tasks.lock().unwrap();
                promise_tasks.pop_front()
            };
            let Some(task) = task else {
                break;
            };
            match task {
                PromiseTask::Resolve { id, value } => {
                    let resolvers = self.promise_resolvers.lock().unwrap().remove(&id);
                    if let Some(resolvers) = resolvers {
                        // Use the already created JS value directly
                        if let Err(e) = resolvers.resolve.call(vec![value]) {
                            log::error!("Failed to resolve promise {}: {:?}", id, e);
                        }
                    }
                }
                PromiseTask::Reject { id, error } => {
                    let resolvers = self.promise_resolvers.lock().unwrap().remove(&id);
                    if let Some(resolvers) = resolvers {
                        let escaped = error.escape_default();
                        match self
                            .context()
                            .eval(&format!("new Error(\"{escaped}\")"), false)
                        {
                            Ok(error_val) => {
                                if let Err(e) = resolvers.reject.call(vec![error_val]) {
                                    log::error!("Failed to reject promise {}: {:?}", id, e);
                                }
                            }
                            Err(e) => {
                                log::error!("Failed to create error for promise {}: {:?}", id, e);
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn prepare_entry(&self) -> Result<(), ExecutionError> {
        let promise = self
            .context()
            .run_module(&get_engine_config().entry_filename)?;

        self.context().resolve_value(promise.into_value())?;

        Ok(())
    }

    /// Tick the VM, executing all pending timers
    pub fn block_on_ticking(&self) {
        loop {
            if self.tick() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }

    fn drain_async_tasks(&self) -> bool {
        let mut drained = false;

        loop {
            let task = {
                let mut async_tasks = self.async_tasks.lock().unwrap();
                async_tasks.pop_front()
            };

            if let Some(task) = task {
                drained = true;
                task(self);
            } else {
                break;
            }
        }

        drained
    }

    fn drain_call_tasks(&self) -> bool {
        let mut drained = false;

        loop {
            let task = {
                let mut call_tasks = self.call_tasks.lock().unwrap();
                call_tasks.pop_front()
            };

            if let Some((name, args, sender)) = task {
                drained = true;
                let _result = self.context().call_function(&name, args);
                sender.send(()).unwrap();
            } else {
                break;
            }
        }

        drained
    }

    fn drain_promise_resolution_tasks(&self) -> bool {
        let has_pending_tasks = !self.promise_tasks.lock().unwrap().is_empty();
        if has_pending_tasks {
            self.process_promise_tasks();
        }

        has_pending_tasks
    }

    fn has_pending_microtasks(&self) -> bool {
        !self.async_tasks.lock().unwrap().is_empty()
            || !self.call_tasks.lock().unwrap().is_empty()
            || !self.promise_tasks.lock().unwrap().is_empty()
    }

    fn run_microtask_checkpoint(&self) {
        loop {
            let mut made_progress = false;

            made_progress |= self.drain_async_tasks();
            made_progress |= self.drain_call_tasks();
            made_progress |= self.drain_promise_resolution_tasks();

            self.context().execute_pending_job().unwrap();

            if !made_progress && !self.has_pending_microtasks() {
                break;
            }
        }
    }

    /// Earliest deadline among pending JS `setTimeout` and `setInterval` timers.
    pub fn next_timer_deadline(&self) -> Option<Instant> {
        self.timer_tasks
            .lock()
            .unwrap()
            .iter()
            .map(|task| task.deadline)
            .min()
    }

    /// Tick the VM, executing all pending timers
    pub fn tick(&self) -> bool {
        if self.to_be_closed {
            return true;
        }

        self.wake_pending.store(false, Ordering::Relaxed);

        self.run_microtask_checkpoint();

        // filter out all tasks that are ready to be executed
        let now = Instant::now();
        let timer_tasks = self.timer_tasks.lock().unwrap();
        let mut tasks_to_execute = timer_tasks
            .iter()
            .filter_map(|task| (task.deadline <= now).then(|| task.clone()))
            .collect::<Vec<_>>();

        // drop the lock before executing the tasks to avoid deadlocks
        drop(timer_tasks);

        // execute the tasks
        for task in tasks_to_execute.drain(..) {
            task.callback.call(vec![]).unwrap();

            self.run_microtask_checkpoint();

            // remove the task from the list
            let mut timer_tasks = self.timer_tasks.lock().unwrap();
            let removed = if let Some(index) = timer_tasks
                .iter()
                .position(|value| value.timer_id == task.timer_id)
            {
                timer_tasks.remove(index);
                true
            } else {
                false
            };

            // Re-queue only if the interval was not cancelled during its callback.
            if removed && task.kind == TimerTaskKind::Interval {
                let deadline = Instant::now() + Duration::from_millis(task.duration.max(0) as u64);

                timer_tasks.push(Rc::new(TimerTask {
                    kind: TimerTaskKind::Interval,
                    timer_id: task.timer_id,
                    duration: task.duration,
                    deadline,
                    callback: task.callback.clone(),
                }));
            }
        }

        false
    }
}

impl Drop for QuickVM {
    fn drop(&mut self) {
        // clear all timer tasks before dropping the vm
        // or memory will leak
        self.to_be_closed = true;
        self.timer_tasks.lock().unwrap().clear();
        self.call_tasks.lock().unwrap().clear();
        self.async_tasks.lock().unwrap().clear();
        self.promise_resolvers.lock().unwrap().clear();
        self.promise_tasks.lock().unwrap().clear();

        crate::ops::websocket::cleanup_websockets(unsafe { self.context.context_raw() } as usize);
    }
}

unsafe extern "C" fn host_promise_rejection_tracker(
    ctx: *mut JSContext,
    _promise: RawJSValue,
    reason: RawJSValue,
    is_handled: bool,
    _opaque: *mut c_void,
) {
    let reason = OwnedJsValue::own(ctx, &reason);
    if !is_handled {
        log::error!(
            "Promise rejection: {}",
            reason
                .js_to_string()
                .unwrap_or("Unknown reason".to_string())
        );
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::sync::{Mutex, Once};
    use std::time::{Duration, Instant};

    use moyu_pal::config::{MoyuConfig, setup_with_config};

    use super::*;

    static TEST_MUTEX: Mutex<()> = Mutex::new(());
    static INIT: Once = Once::new();
    static WAKE_COUNT: AtomicUsize = AtomicUsize::new(0);

    fn init_vm_env() {
        INIT.call_once(|| {
            let _ = setup_with_config(MoyuConfig {
                entry: Some("./index.json".to_string()),
                ..Default::default()
            });
            crate::set_vm_wake_hook(Arc::new(|| {
                WAKE_COUNT.fetch_add(1, Ordering::SeqCst);
            }));
        });
    }

    fn read_log(vm: &QuickVM) -> Vec<String> {
        let joined = vm
            .context()
            .eval("globalThis.__log.join('|')", false)
            .unwrap()
            .js_to_string()
            .unwrap();
        if joined.is_empty() {
            Vec::new()
        } else {
            joined.split('|').map(str::to_string).collect()
        }
    }

    fn wait_for_tick(vm: &QuickVM, predicate: impl Fn() -> bool) {
        let limit = Instant::now() + Duration::from_secs(2);
        while !predicate() {
            assert!(Instant::now() < limit, "timed out waiting for timer tick");
            std::thread::sleep(Duration::from_millis(5));
            vm.tick();
        }
    }

    #[test]
    fn set_timeout_orders_execution_updates_deadline_and_wakes_host() {
        let _guard = TEST_MUTEX.lock().unwrap();
        init_vm_env();

        let vm = QuickVM::new();
        let before_wake = WAKE_COUNT.load(Ordering::SeqCst);

        vm.context()
            .eval(
                r#"
                globalThis.__log = [];
                setTimeout(() => globalThis.__log.push("slow"), 80);
                setTimeout(() => globalThis.__log.push("fast"), 20);
                "#,
                false,
            )
            .unwrap();

        assert_eq!(WAKE_COUNT.load(Ordering::SeqCst), before_wake + 1);
        let first_deadline = vm.next_timer_deadline().expect("timer deadline expected");
        assert!(first_deadline > Instant::now());

        // Ticking immediately must not fire pending timers prematurely.
        vm.tick();
        assert!(read_log(&vm).is_empty());

        wait_for_tick(&vm, || !read_log(&vm).is_empty());
        assert_eq!(read_log(&vm), vec!["fast"]);
        assert!(vm.next_timer_deadline().is_some());

        wait_for_tick(&vm, || read_log(&vm).len() == 2);
        assert_eq!(read_log(&vm), vec!["fast", "slow"]);
        assert!(vm.next_timer_deadline().is_none());
    }

    #[test]
    fn clear_timeout_cancels_timer_and_clears_deadline() {
        let _guard = TEST_MUTEX.lock().unwrap();
        init_vm_env();

        let vm = QuickVM::new();
        vm.context()
            .eval(
                r#"
                globalThis.__log = [];
                const id = setTimeout(() => globalThis.__log.push("fired"), 15);
                clearTimeout(id);
                "#,
                false,
            )
            .unwrap();

        assert!(vm.next_timer_deadline().is_none());
        std::thread::sleep(Duration::from_millis(35));
        vm.tick();
        assert!(read_log(&vm).is_empty());
    }

    #[test]
    fn set_interval_repeats_interleaves_microtasks_and_stops_on_clear() {
        let _guard = TEST_MUTEX.lock().unwrap();
        init_vm_env();

        let vm = QuickVM::new();
        vm.context()
            .eval(
                r#"
                globalThis.__log = [];
                let count = 0;
                const id = setInterval(() => {
                    count += 1;
                    const n = count;
                    globalThis.__log.push("tick" + n);
                    Promise.resolve().then(() => globalThis.__log.push("micro" + n));
                    if (count === 2) {
                        clearInterval(id);
                    }
                }, 15);
                "#,
                false,
            )
            .unwrap();

        wait_for_tick(&vm, || vm.next_timer_deadline().is_none());
        assert_eq!(read_log(&vm), vec!["tick1", "micro1", "tick2", "micro2"]);
    }

    #[test]
    fn on_vm_thread_and_zero_or_negative_timeout_execute_in_tick() {
        let _guard = TEST_MUTEX.lock().unwrap();
        init_vm_env();

        let vm = QuickVM::new();
        vm.context()
            .eval(
                r#"
                globalThis.__log = [];
                setTimeout(() => globalThis.__log.push("neg"), -10);
                setTimeout(() => globalThis.__log.push("zero"), 0);
                "#,
                false,
            )
            .unwrap();

        let before_wake = WAKE_COUNT.load(Ordering::SeqCst);
        vm.on_vm_thread(|vm_ref| {
            vm_ref
                .context()
                .eval("globalThis.__log.push('host')", false)
                .unwrap();
        });
        assert!(WAKE_COUNT.load(Ordering::SeqCst) >= before_wake);

        vm.tick();
        let log = read_log(&vm);
        assert_eq!(log.first().map(String::as_str), Some("host"));
        assert_eq!(log.len(), 3);
        assert!(log.iter().any(|entry| entry == "neg"));
        assert!(log.iter().any(|entry| entry == "zero"));
        assert!(vm.next_timer_deadline().is_none());
    }

    #[test]
    fn chained_timeout_inside_callback_rearms_wake_and_deadline() {
        let _guard = TEST_MUTEX.lock().unwrap();
        init_vm_env();

        let vm = QuickVM::new();
        let wake_before_first = WAKE_COUNT.load(Ordering::SeqCst);

        vm.context()
            .eval(
                r#"
                globalThis.__log = [];
                setTimeout(() => {
                    globalThis.__log.push("first");
                    setTimeout(() => globalThis.__log.push("second"), 40);
                }, 10);
                "#,
                false,
            )
            .unwrap();

        assert_eq!(WAKE_COUNT.load(Ordering::SeqCst), wake_before_first + 1);
        let wake_before_chain = WAKE_COUNT.load(Ordering::SeqCst);

        wait_for_tick(&vm, || !read_log(&vm).is_empty());
        assert_eq!(read_log(&vm), vec!["first"]);
        // tick() reset wake_pending before running the callback, so the chained timer must wake again.
        assert_eq!(WAKE_COUNT.load(Ordering::SeqCst), wake_before_chain + 1);
        assert!(vm.next_timer_deadline().is_some());

        wait_for_tick(&vm, || read_log(&vm).len() == 2);
        assert_eq!(read_log(&vm), vec!["first", "second"]);
        assert!(vm.next_timer_deadline().is_none());
    }
}
