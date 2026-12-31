//! `happyview-quickjs`: the QuickJS-ng engine HappyView's QuickJS
//! interpreters share — the event loop, the library bridge, the built-ins,
//! the budgets, `ctx`, the sandbox and the error contract — behind the two
//! entry points an interpreter plugin's exports call.
//!
//! It is not a plugin. Each language is a `cdylib` of its own that names its
//! [`Frontend`] and wires it into `interpreter_plugin!`, so a language is an
//! install of its own while everything a script can observe at run time is
//! one implementation.

mod artifact;
mod backend;
mod bridge;
mod budget;
mod builtins;
mod calls;
#[cfg(any(test, feature = "testing"))]
pub mod conformance;
mod convert;
mod ctx;
mod declarations;
mod imports;
mod positions;
mod sandbox;
mod scan;
mod test;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use happyview_plugin_sdk::{
    ChunkRole, ExecuteInput, ExecuteLimits, ExecuteOutput, ImportRef, PluginError, ScriptErrorKind,
    ScriptKind, ScriptValueKind, ValidateError, ValidateInput, ValidateOutput,
};
use rquickjs::module::WriteOptions;
use rquickjs::prelude::Coerced;
use rquickjs::{Ctx, FromJs, Module, Promise, Value};

#[cfg(any(test, feature = "testing"))]
pub use backend::fake;
pub use backend::Backend;
use budget::Budget;
use calls::{Calls, ClearOnDrop, Unsettled};
pub use declarations::{declarations, render as render_declarations};
pub use positions::{remap, Chunks, Mapping, Position, SourceMap};

/// The step from what an author wrote to the JavaScript QuickJS compiles.
/// It is the only thing a language plugin supplies: what runs afterwards,
/// and every error it can raise, is the engine's.
pub trait Frontend {
    /// The script as JavaScript, or why it cannot be one. Each refusal
    /// already carries its line in the author's own source, because the
    /// front end is the only thing that knows where that is.
    fn prepare(&self, source: &str) -> Result<Prepared, Vec<ValidateError>>;

    /// A map [`Prepared::source_map`] carried, read back. An artifact keeps
    /// its map as text, and a run from the artifact reads it here rather
    /// than preparing the source again.
    fn read_map(&self, _json: &str) -> Result<SourceMap, String> {
        Err("this language's front end writes no source map".to_string())
    }
}

/// A script ready for the engine.
pub struct Prepared {
    /// The ES module QuickJS compiles.
    pub code: String,
    /// Where `code` came from in the source, when the front end moved
    /// anything. `None` says every position is already the author's.
    pub map: Option<SourceMap>,
    /// `map` as text this front end's [`Frontend::read_map`] reads back,
    /// which is what a prepared artifact keeps.
    pub source_map: Option<String>,
}

/// JavaScript itself, which is what the engine already runs: nothing to
/// prepare and nothing to refuse.
pub struct JavaScript;

impl Frontend for JavaScript {
    fn prepare(&self, source: &str) -> Result<Prepared, Vec<ValidateError>> {
        Ok(Prepared {
            code: source.to_string(),
            map: None,
            source_map: None,
        })
    }
}

pub const MISSING_HANDLE: &str = "script must export a default function";

/// The chunk name of a script no file names: one saved in the dashboard.
const DEFAULT_CHUNK: &str = happyview_plugin_sdk::DEFAULT_CHUNK_NAME;

/// Validation carries no operator limits, so it works from a fixed pair:
/// large enough for any file-scope work a script does while loading, small
/// enough that a loop at that scope ends rather than hanging the editor.
const VALIDATE_LIMITS: ExecuteLimits = ExecuteLimits {
    instructions: Some(1_000_000),
    memory_bytes: 64 * 1024 * 1024,
};

/// How many named imports validation learns before it gives up. Each costs
/// one more pass, and a script with more than this is not one a person
/// wrote.
const MAX_STUBBED_IMPORTS: usize = 256;

// `removed_globals` is read by neither entry point. It is the host's list
// of HappyView v2's Lua globals, which the Lua plugin's guard turns into a
// sentence naming the codemod; no script in a QuickJS language predates v3,
// so there is nothing for that sentence to send anyone to, and reading an
// undeclared name in a module is already a `ReferenceError` naming it.

/// Run a script against the host this module is instantiated by: what an
/// interpreter plugin's `execute` export calls.
pub fn execute(
    frontend: &'static dyn Frontend,
    input: &ExecuteInput,
) -> Result<ExecuteOutput, PluginError> {
    execute_with(frontend, input, Rc::new(backend::Host))
}

/// [`execute`] against `backend`, which a test chooses.
pub fn execute_with(
    frontend: &'static dyn Frontend,
    input: &ExecuteInput,
    backend: Rc<dyn Backend>,
) -> Result<ExecuteOutput, PluginError> {
    let body = match body(frontend, input)? {
        Ok(body) => body,
        Err(errors) => return Ok(not_prepared(errors, &input.chunk_name)),
    };
    let (runtime, budget) = budget::runtime().map_err(interpreter_error)?;
    let calls = Rc::new(Calls::new(backend.clone()));
    let project = Rc::new(imports::Project::new(
        frontend,
        backend.clone(),
        &input.chunk_name,
        body,
        &input.libraries,
    ));
    let suite = (input.kind == ScriptKind::Test)
        .then(|| test::Suite::new(&input.chunk_name, project.clone()));
    runtime.set_loader(
        imports::Specifiers::running(project.clone()),
        imports::Load {
            project: project.clone(),
            libraries: imports::Libraries::new(backend.clone(), &input.libraries, calls.clone()),
            tests: suite.clone(),
        },
    );
    let context = sandbox::create(&runtime, backend.clone()).map_err(interpreter_error)?;
    budget::install(&runtime, &budget, &input.limits);

    context.with(|ctx| {
        let _clear = ClearOnDrop(&calls);
        let output = run(
            &ctx,
            &project,
            input,
            &backend,
            &calls,
            &budget,
            suite.as_deref(),
        );
        if let Some(suite) = &suite {
            suite.release();
        }
        output
    })
}

/// The script as the loader will declare it: this build's bytecode when the
/// host sent some, the front end's output otherwise. The outer `Err` is an
/// artifact this build cannot load with no source to fall back to, which is
/// the host's to fix rather than the script's.
fn body(
    frontend: &dyn Frontend,
    input: &ExecuteInput,
) -> Result<Result<imports::Body, Vec<ValidateError>>, PluginError> {
    match imports::Body::from_artifact(frontend, input.artifact.as_ref(), &input.source) {
        Ok(Some(body)) => Ok(Ok(body)),
        Ok(None) => Ok(frontend.prepare(&input.source).map(imports::Body::Source)),
        Err(why) => Err(interpreter_error(why)),
    }
}

fn run<'js>(
    ctx: &Ctx<'js>,
    project: &imports::Project,
    input: &ExecuteInput,
    backend: &Rc<dyn Backend>,
    calls: &Calls,
    budget: &Budget,
    suite: Option<&test::Suite>,
) -> Result<ExecuteOutput, PluginError> {
    // Borrowed only once a run has failed: a dynamic import inside the event
    // loop adds a module to `chunks` while the run is in flight.
    let failed = |kind: ScriptErrorKind, e: rquickjs::Error| {
        script_failure(ctx, kind, e, budget, &project.chunks.borrow())
    };
    let entry = match Module::declare(
        ctx.clone(),
        imports::ENTRY,
        imports::entry_source(project.main()),
    ) {
        Ok(entry) => entry,
        Err(e) => return Ok(failed(ScriptErrorKind::Syntax, e)),
    };
    // File scope, top-level `await` included, settles through the same loop
    // a handler's promise does, before `handle` is ever called.
    let entry = match entry.eval() {
        Ok((entry, evaluated)) => {
            match wait(
                ctx,
                calls,
                &evaluated,
                budget,
                &project.chunks,
                "the module",
            )? {
                Ok(_) => entry,
                Err(failure) => return Ok(failure),
            }
        }
        Err(e) => return Ok(failed(ScriptErrorKind::Runtime, e)),
    };
    // A test file has no default export: running its collected tests is the
    // run.
    if let Some(suite) = suite {
        return run_tests(ctx, suite, project, calls, budget);
    }
    let handle: Value = match entry
        .get::<_, rquickjs::Object>("default")
        .and_then(|main| main.get("default"))
    {
        Ok(handle) => handle,
        Err(e) => return Ok(failed(ScriptErrorKind::Runtime, e)),
    };
    let Some(handle) = handle.into_function() else {
        return Ok(failure(ScriptErrorKind::MissingHandle, MISSING_HANDLE));
    };

    // A ceiling small enough to refuse the arguments is the script's limit
    // being reached, not the interpreter failing.
    let arguments = convert::to_js(ctx, &input.input)
        .and_then(|argument| Ok((argument, ctx::build(ctx, &input.context, backend)?)));
    let returned = match arguments.and_then(|arguments| handle.call::<_, Value>(arguments)) {
        Ok(returned) => returned,
        Err(e) => return Ok(failed(ScriptErrorKind::Runtime, e)),
    };
    let returned = match returned.clone().into_promise() {
        Some(promise) => match wait(
            ctx,
            calls,
            &promise,
            budget,
            &project.chunks,
            "handle's promise",
        )? {
            Ok(value) => value,
            Err(failure) => return Ok(failure),
        },
        None => returned,
    };

    // A run that reached a normal return with its budget spent caught the
    // interrupt's consequences somewhere — an `await` on a call the
    // interrupted code had started, say — and the limit wins regardless.
    if budget.is_spent() {
        return Ok(failure(ScriptErrorKind::Timeout, budget::SPENT));
    }

    let value_kind = value_kind(&returned);
    match convert::to_json(ctx, returned) {
        Ok(value) => Ok(ExecuteOutput::Returned { value, value_kind }),
        Err(e) => Ok(failed(ScriptErrorKind::Runtime, e)),
    }
}

/// A test file's run: file scope has collected the tests, and the library's
/// runner runs them, each reporting as it ends.
fn run_tests<'js>(
    ctx: &Ctx<'js>,
    suite: &test::Suite,
    project: &imports::Project,
    calls: &Calls,
    budget: &Budget,
) -> Result<ExecuteOutput, PluginError> {
    let failed = |kind: ScriptErrorKind, e: rquickjs::Error| {
        script_failure(ctx, kind, e, budget, &project.chunks.borrow())
    };
    let Some(runner) = suite.runner(ctx).map_err(interpreter_error)? else {
        return Ok(ExecuteOutput::Returned {
            value: serde_json::json!({"passed": 0, "failed": 0, "skipped": 0}),
            value_kind: ScriptValueKind::Object,
        });
    };
    let counts = match runner.call::<_, Value>(()) {
        Ok(value) => match value.clone().into_promise() {
            Some(promise) => match wait(
                ctx,
                calls,
                &promise,
                budget,
                &project.chunks,
                "the test run",
            )? {
                Ok(counts) => counts,
                Err(failure) => return Ok(failure),
            },
            None => value,
        },
        Err(e) => return Ok(failed(ScriptErrorKind::Runtime, e)),
    };
    match convert::to_json(ctx, counts) {
        Ok(value) => Ok(ExecuteOutput::Returned {
            value,
            value_kind: ScriptValueKind::Object,
        }),
        Err(e) => Ok(failed(ScriptErrorKind::Runtime, e)),
    }
}

/// `promise`'s value, or the output the run ends with instead. The outer
/// error is the host refusing a wait, which is this plugin failing.
fn wait<'js>(
    ctx: &Ctx<'js>,
    calls: &Calls,
    promise: &Promise<'js>,
    budget: &Budget,
    chunks: &RefCell<Chunks>,
    what: &str,
) -> Result<Result<Value<'js>, ExecuteOutput>, PluginError> {
    match calls.run(ctx, promise, budget) {
        Ok(value) => Ok(Ok(value)),
        Err(Unsettled::Thrown(e)) => Ok(Err(script_failure(
            ctx,
            ScriptErrorKind::Runtime,
            e,
            budget,
            &chunks.borrow(),
        ))),
        Err(Unsettled::Spent) => Ok(Err(failure(ScriptErrorKind::Timeout, budget::SPENT))),
        Err(Unsettled::Stuck) => Ok(Err(failure(ScriptErrorKind::Runtime, never_settled(what)))),
        Err(Unsettled::Host(e)) => Err(e),
    }
}

/// The deadlock: the queue is dry, no call is in flight, and the promise is
/// still pending, so nothing can ever settle it.
fn never_settled(what: &str) -> String {
    format!("{what} never settled: nothing it is waiting on can still happen")
}

type Wanted = Rc<RefCell<BTreeMap<String, BTreeSet<String>>>>;

/// Whether a script is runnable, without running `handle`: what an
/// interpreter plugin's `validate` export calls.
pub fn validate(
    frontend: &dyn Frontend,
    input: &ValidateInput,
) -> Result<ValidateOutput, PluginError> {
    let prepared = match frontend.prepare(&input.source) {
        Ok(prepared) => prepared,
        Err(errors) => {
            return Ok(ValidateOutput {
                valid: false,
                errors,
                ..ValidateOutput::default()
            })
        }
    };
    let name = input.chunk_name.as_deref().unwrap_or(DEFAULT_CHUNK);
    let wanted: Wanted = Rc::new(RefCell::new(BTreeMap::new()));
    for _ in 0..=MAX_STUBBED_IMPORTS {
        match validate_once(&prepared, name, input, &wanted)? {
            Attempt::Done(output) => return Ok(output),
            Attempt::Wants(module, export) => {
                // A name already stubbed and still missing is not one more
                // pass can supply.
                if !wanted
                    .borrow_mut()
                    .entry(module.clone())
                    .or_default()
                    .insert(export.clone())
                {
                    return Ok(invalid(
                        ScriptErrorKind::Runtime,
                        None,
                        format!("could not find export '{export}' in module '{module}'"),
                    ));
                }
            }
        }
    }
    Ok(invalid(
        ScriptErrorKind::Runtime,
        None,
        format!("more than {MAX_STUBBED_IMPORTS} named imports"),
    ))
}

enum Attempt {
    Done(ValidateOutput),
    /// Linking failed for want of this export from this stubbed module.
    Wants(String, String),
}

/// Compile and evaluate file scope with every import a stub, then check for
/// a default export that is a function. Evaluating under a budget is the
/// point: a loop at file scope fails rather than hanging the editor.
fn validate_once(
    prepared: &Prepared,
    name: &str,
    input: &ValidateInput,
    wanted: &Wanted,
) -> Result<Attempt, PluginError> {
    let (runtime, budget) = budget::runtime().map_err(interpreter_error)?;
    let backend: Rc<dyn Backend> = Rc::new(backend::Validating);
    let calls = Calls::new(backend.clone());
    runtime.set_loader(
        imports::Specifiers::validating(),
        imports::Stubs {
            wanted: wanted.clone(),
        },
    );
    let context = sandbox::create(&runtime, backend).map_err(interpreter_error)?;
    budget::install(&runtime, &budget, &VALIDATE_LIMITS);
    let mut chunks = Chunks::default();
    chunks.insert(name, prepared.map.clone());

    context.with(|ctx| {
        let _clear = ClearOnDrop(&calls);
        let refused = |kind, e| -> Attempt {
            let thrown = describe(&ctx, e, &chunks);
            if let Some((module, export)) = imports::missing_export(&thrown.text) {
                return Attempt::Wants(module, export);
            }
            let kind = if budget.is_spent() {
                ScriptErrorKind::Timeout
            } else {
                compile_kind(kind, &thrown)
            };
            Attempt::Done(invalid(kind, thrown.line, thrown.message))
        };
        let done = |kind, message: &str| Attempt::Done(invalid(kind, None, message));

        let module = match Module::declare(ctx.clone(), name, prepared.code.as_str()) {
            Ok(module) => module,
            Err(e) => return Ok(refused(ScriptErrorKind::Syntax, e)),
        };
        // Written before file scope runs: what is kept is the compiled
        // module, and evaluating it replaces its function object.
        let bytes = if input.prepare {
            Some(
                module
                    .write(WriteOptions::default())
                    .map_err(interpreter_error)?,
            )
        } else {
            None
        };
        let module = match module.eval() {
            Ok((module, evaluated)) => match calls.run(&ctx, &evaluated, &budget) {
                Ok(_) => module,
                Err(Unsettled::Thrown(e)) => return Ok(refused(ScriptErrorKind::Runtime, e)),
                Err(Unsettled::Spent) => {
                    return Ok(done(ScriptErrorKind::Timeout, budget::SPENT));
                }
                Err(Unsettled::Stuck) => {
                    return Ok(done(ScriptErrorKind::Runtime, &never_settled("the module")));
                }
                Err(Unsettled::Host(e)) => return Err(e),
            },
            Err(e) => return Ok(refused(ScriptErrorKind::Runtime, e)),
        };
        let valid = || {
            Attempt::Done(ValidateOutput {
                valid: true,
                artifact: bytes
                    .clone()
                    .map(|bytes| artifact::prepared(bytes, prepared.source_map.clone())),
                imports: literal_imports(prepared),
                ..ValidateOutput::default()
            })
        };
        // A module or a test is imported or run, never called, so it has no
        // default export to require.
        if input.role != ChunkRole::Handler {
            return Ok(valid());
        }
        Ok(match module.get::<_, Value>("default") {
            Ok(handle) if handle.is_function() => valid(),
            Ok(_) => done(ScriptErrorKind::MissingHandle, MISSING_HANDLE),
            Err(e) => refused(ScriptErrorKind::Runtime, e),
        })
    })
}

/// The literal relative imports in what QuickJS compiles, each placed on the
/// author's line through the front end's map.
fn literal_imports(prepared: &Prepared) -> Vec<ImportRef> {
    scan::relative_imports(&prepared.code)
        .into_iter()
        .map(|(specifier, at)| ImportRef {
            specifier,
            line: positions::remap(prepared.map.as_ref(), at).line,
        })
        .collect()
}

/// The host branches three ways on what a script returned, and a JSON `null`
/// cannot tell a returned nothing from a returned null — so both of
/// JavaScript's nothings are "nothing", and the host is never asked to tell
/// them apart.
fn value_kind(value: &Value) -> ScriptValueKind {
    if value.is_undefined() || value.is_null() {
        ScriptValueKind::None
    } else if value.is_object() {
        ScriptValueKind::Object
    } else {
        ScriptValueKind::Other
    }
}

/// A script its front end refused, as the run's failure: the first refusal
/// is what a caller is shown and placed by, and the event log gets them all.
fn not_prepared(errors: Vec<ValidateError>, chunk: &str) -> ExecuteOutput {
    let raw = errors
        .iter()
        .map(|error| match error.line {
            Some(line) => format!("line {line}: {}", error.message),
            None => error.message.clone(),
        })
        .collect::<Vec<_>>()
        .join("\n");
    match errors.into_iter().next() {
        Some(first) => ExecuteOutput::Error {
            kind: first.kind,
            message: first.message,
            chunk: first
                .line
                .filter(|_| chunk != DEFAULT_CHUNK)
                .map(|_| chunk.to_string()),
            line: first.line,
            raw,
        },
        None => failure(ScriptErrorKind::Syntax, "the script could not be prepared"),
    }
}

fn failure(kind: ScriptErrorKind, message: impl Into<String>) -> ExecuteOutput {
    let message = message.into();
    ExecuteOutput::Error {
        kind,
        raw: message.clone(),
        message,
        line: None,
        chunk: None,
    }
}

/// A failure the script earned. `kind` is read from the run rather than
/// from the text: a spent budget may finally surface as whatever error the
/// script was in the middle of.
fn script_failure(
    ctx: &Ctx<'_>,
    default: ScriptErrorKind,
    error: rquickjs::Error,
    budget: &Budget,
    chunks: &Chunks,
) -> ExecuteOutput {
    let thrown = describe(ctx, error, chunks);
    let default = compile_kind(default, &thrown);
    let (kind, message) = if budget.is_spent() {
        (ScriptErrorKind::Timeout, budget::SPENT.to_string())
    } else if thrown.memory && budget.refused_memory() {
        (ScriptErrorKind::Memory, budget::OUT_OF_MEMORY.to_string())
    } else {
        (default, thrown.message)
    };
    ExecuteOutput::Error {
        kind,
        message,
        line: thrown.line,
        raw: thrown.raw,
        chunk: thrown.chunk,
    }
}

/// Why compiling failed. QuickJS resolves and loads a module's imports while
/// compiling it, so a compile can fail for a reason that is not the
/// script's syntax — an import nothing serves — and calling that a syntax
/// error would send an author looking for a missing brace. Only a
/// `SyntaxError` is `syntax`; anything else is `runtime`, as anything else
/// raised while a Lua chunk loads is.
fn compile_kind(default: ScriptErrorKind, thrown: &Thrown) -> ScriptErrorKind {
    match default {
        ScriptErrorKind::Syntax if !thrown.syntax => ScriptErrorKind::Runtime,
        other => other,
    }
}

/// What was thrown, read into text while the context still holds it.
pub(crate) struct Thrown {
    /// An error's own `message`, with no name: what QuickJS's link failures
    /// are matched on.
    text: String,
    /// What a caller is shown: the message, prefixed with the error's name
    /// unless that is plain `Error`, so `throw new Error("boom")` reads as
    /// `boom` and a `TypeError` says that it is one.
    pub(crate) message: String,
    /// The project module `line` is in, unless that is the dashboard's script.
    pub(crate) chunk: Option<String>,
    pub(crate) line: Option<u32>,
    /// The name, message and stack whole, for the event log.
    raw: String,
    /// Whether this is what QuickJS throws when an allocation is refused:
    /// an `InternalError` saying so when it can allocate one, and a bare
    /// `null` when it cannot. A script can throw either, so it counts only
    /// alongside the ceiling's own record of a refusal.
    memory: bool,
    /// Whether it is a `SyntaxError`.
    syntax: bool,
}

impl Thrown {
    fn plain(text: String, memory: bool) -> Self {
        Self {
            message: text.clone(),
            raw: text.clone(),
            text,
            chunk: None,
            line: None,
            memory,
            syntax: false,
        }
    }
}

/// What was thrown, with every position in it the author's: `chunks` holds
/// each project module's map, and none for a module that moved nothing.
fn describe(ctx: &Ctx<'_>, error: rquickjs::Error, chunks: &Chunks) -> Thrown {
    match error {
        rquickjs::Error::Exception => describe_value(ctx, ctx.catch(), chunks),
        rquickjs::Error::Allocation => Thrown::plain(budget::OUT_OF_MEMORY.to_string(), true),
        other => Thrown::plain(other.to_string(), false),
    }
}

pub(crate) fn describe_value<'js>(ctx: &Ctx<'js>, value: Value<'js>, chunks: &Chunks) -> Thrown {
    let read = |name: &str| -> Option<String> {
        let object = value.as_object()?;
        match object.get::<_, Option<Coerced<String>>>(name) {
            Ok(text) => text.map(|text| text.0),
            Err(_) => {
                // A getter that throws while an error is being read leaves
                // its own exception behind; it is not the one being reported.
                ctx.catch();
                None
            }
        }
    };

    if value.is_error() {
        let name = read("name").unwrap_or_else(|| "Error".to_string());
        let text = read("message").unwrap_or_default();
        let stack = chunks.remap_frames(&read("stack").unwrap_or_default());
        let place = chunks.line_of(&stack);
        let message = if name == "Error" {
            text.clone()
        } else {
            format!("{name}: {text}")
        };
        let mut raw = format!("{name}: {text}");
        if !stack.trim().is_empty() {
            raw.push('\n');
            raw.push_str(stack.trim_end());
        }
        return Thrown {
            syntax: name == "SyntaxError",
            // The dashboard's chunk names no file anyone could open.
            chunk: place
                .as_ref()
                .map(|(chunk, _)| chunk.clone())
                .filter(|chunk| chunk != DEFAULT_CHUNK),
            line: place.map(|(_, line)| line),
            memory: name == "InternalError" && text == budget::OUT_OF_MEMORY,
            text,
            message,
            raw,
        };
    }

    // `throw "text"`, or anything else that is not an `Error`: its own
    // string form, and no stack to place it.
    let memory = value.is_null();
    let text = match Coerced::<String>::from_js(ctx, value) {
        Ok(text) => text.0,
        Err(_) => {
            ctx.catch();
            "a value with no string form was thrown".to_string()
        }
    };
    Thrown::plain(text, memory)
}

fn invalid(kind: ScriptErrorKind, line: Option<u32>, message: impl Into<String>) -> ValidateOutput {
    ValidateOutput {
        valid: false,
        errors: vec![ValidateError {
            kind,
            line,
            message: message.into(),
        }],
        ..ValidateOutput::default()
    }
}

/// A runtime that cannot be built, or a handler artifact this build cannot
/// use with no source behind it, is the interpreter or the host failing,
/// not the script, so it leaves as an envelope error rather than as a
/// script result.
fn interpreter_error(e: impl ToString) -> PluginError {
    PluginError::new("INTERPRETER_ERROR", e.to_string())
}

#[cfg(test)]
mod tests;
