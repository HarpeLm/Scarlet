use std::collections::{HashMap, VecDeque};
use std::rc::Rc;

use crate::dom::NodeId;
use crate::js::ast::{BinaryOp, Expr, Program, Stmt, UnaryOp, VarKind};
use crate::js::value::{
    Chunk, Constant, FunctionProto, GcHeap, GcRef, HeapObject, JsValue, NativeFnId, OpCode,
    PromiseState,
};

/// Interface hôte permettant à la VM d'interagir avec le DOM et les timers sans couplage circulaire.
pub trait HostBridge {
    fn get_dom_property(
        &mut self,
        node: NodeId,
        prop: &str,
        vm: &mut Vm,
    ) -> Result<JsValue, String>;
    fn set_dom_property(
        &mut self,
        node: NodeId,
        prop: &str,
        value: JsValue,
        vm: &mut Vm,
    ) -> Result<(), String>;
    fn call_dom_method(
        &mut self,
        node: NodeId,
        method: &str,
        args: Vec<JsValue>,
        vm: &mut Vm,
    ) -> Result<JsValue, String>;
    fn call_host_fn(
        &mut self,
        name: &str,
        args: Vec<JsValue>,
        vm: &mut Vm,
    ) -> Result<JsValue, String>;
}

/// Pont hôte vide pour exécuter du JS pur sans DOM.
pub struct NoopHost;

impl HostBridge for NoopHost {
    fn get_dom_property(&mut self, _: NodeId, _: &str, _: &mut Vm) -> Result<JsValue, String> {
        Ok(JsValue::Undefined)
    }
    fn set_dom_property(
        &mut self,
        _: NodeId,
        _: &str,
        _: JsValue,
        _: &mut Vm,
    ) -> Result<(), String> {
        Ok(())
    }
    fn call_dom_method(
        &mut self,
        _: NodeId,
        method: &str,
        _: Vec<JsValue>,
        _: &mut Vm,
    ) -> Result<JsValue, String> {
        Err(format!("méthode DOM non disponible sans hôte: {method}"))
    }
    fn call_host_fn(&mut self, name: &str, _: Vec<JsValue>, _: &mut Vm) -> Result<JsValue, String> {
        Err(format!("fonction hôte inconnue: {name}"))
    }
}

struct LoopContext {
    continue_target: usize,
    break_jumps: Vec<usize>,
    continue_jumps: Vec<usize>,
}

struct Compiler {
    chunk: Chunk,
    loops: Vec<LoopContext>,
    temp_counter: usize,
}

impl Compiler {
    fn new() -> Self {
        Self {
            chunk: Chunk::default(),
            loops: Vec::new(),
            temp_counter: 0,
        }
    }

    fn compile_program(program: &Program) -> FunctionProto {
        let mut c = Self::new();
        let len = program.body.len();
        for (idx, stmt) in program.body.iter().enumerate() {
            let is_last_expr = idx + 1 == len && matches!(stmt, Stmt::Expr(_));
            if is_last_expr {
                if let Stmt::Expr(e) = stmt {
                    c.compile_expr(e);
                    c.chunk.emit(OpCode::Return);
                    return FunctionProto {
                        name: None,
                        params: Vec::new(),
                        chunk: c.chunk,
                    };
                }
            } else {
                c.compile_stmt(stmt);
            }
        }
        c.chunk.emit(OpCode::LoadUndefined);
        c.chunk.emit(OpCode::Return);
        FunctionProto {
            name: None,
            params: Vec::new(),
            chunk: c.chunk,
        }
    }

    fn compile_function(name: Option<String>, params: Vec<String>, body: &[Stmt]) -> FunctionProto {
        let mut c = Self::new();
        for stmt in body {
            c.compile_stmt(stmt);
        }
        c.chunk.emit(OpCode::LoadUndefined);
        c.chunk.emit(OpCode::Return);
        FunctionProto {
            name,
            params,
            chunk: c.chunk,
        }
    }

    fn patch_jump(&mut self, idx: usize, target: usize) {
        match &mut self.chunk.code[idx] {
            OpCode::Jump(t)
            | OpCode::JumpIfFalse(t)
            | OpCode::JumpIfTrue(t)
            | OpCode::JumpIfNotNullish(t)
            | OpCode::PushTry(t) => *t = target,
            _ => panic!("instruction non patchable à {idx}"),
        }
    }

    fn compile_stmt(&mut self, stmt: &Stmt) {
        match stmt {
            Stmt::Empty => {}
            Stmt::Expr(e) => {
                self.compile_expr(e);
                self.chunk.emit(OpCode::Pop);
            }
            Stmt::VarDecl { name, init, .. } => {
                if let Some(expr) = init {
                    self.compile_expr(expr);
                } else {
                    self.chunk.emit(OpCode::LoadUndefined);
                }
                self.chunk.emit(OpCode::DefineVar(name.clone()));
            }
            Stmt::Block(stmts) => {
                for s in stmts {
                    self.compile_stmt(s);
                }
            }
            Stmt::If {
                cond,
                then_branch,
                else_branch,
            } => {
                self.compile_expr(cond);
                let jmp_else = self.chunk.emit(OpCode::JumpIfFalse(0));
                self.compile_stmt(then_branch);
                if let Some(else_stmt) = else_branch {
                    let jmp_end = self.chunk.emit(OpCode::Jump(0));
                    self.patch_jump(jmp_else, self.chunk.code.len());
                    self.compile_stmt(else_stmt);
                    self.patch_jump(jmp_end, self.chunk.code.len());
                } else {
                    self.patch_jump(jmp_else, self.chunk.code.len());
                }
            }
            Stmt::While { cond, body } => {
                let start = self.chunk.code.len();
                self.loops.push(LoopContext {
                    continue_target: start,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                });
                self.compile_expr(cond);
                let exit_jmp = self.chunk.emit(OpCode::JumpIfFalse(0));
                self.compile_stmt(body);
                self.chunk.emit(OpCode::Jump(start));
                let end = self.chunk.code.len();
                self.patch_jump(exit_jmp, end);
                let ctx = self.loops.pop().unwrap();
                for j in ctx.break_jumps {
                    self.patch_jump(j, end);
                }
                for j in ctx.continue_jumps {
                    self.patch_jump(j, ctx.continue_target);
                }
            }
            Stmt::For {
                init,
                cond,
                update,
                body,
            } => {
                if let Some(init_stmt) = init {
                    self.compile_stmt(init_stmt);
                }
                let cond_pos = self.chunk.code.len();
                self.loops.push(LoopContext {
                    continue_target: cond_pos,
                    break_jumps: Vec::new(),
                    continue_jumps: Vec::new(),
                });
                let exit_jmp = if let Some(c) = cond {
                    self.compile_expr(c);
                    Some(self.chunk.emit(OpCode::JumpIfFalse(0)))
                } else {
                    None
                };
                self.compile_stmt(body);
                let update_pos = self.chunk.code.len();
                if let Some(upd) = update {
                    self.compile_expr(upd);
                    self.chunk.emit(OpCode::Pop);
                }
                self.chunk.emit(OpCode::Jump(cond_pos));
                let end = self.chunk.code.len();
                if let Some(j) = exit_jmp {
                    self.patch_jump(j, end);
                }
                let ctx = self.loops.pop().unwrap();
                for j in ctx.break_jumps {
                    self.patch_jump(j, end);
                }
                for j in ctx.continue_jumps {
                    self.patch_jump(j, update_pos);
                }
            }
            Stmt::ForOf {
                kind,
                binding,
                iterable,
                body,
            } => {
                let id = self.temp_counter;
                self.temp_counter += 1;
                let arr_name = format!("__forof_arr_{id}");
                let idx_name = format!("__forof_idx_{id}");

                self.compile_stmt(&Stmt::VarDecl {
                    kind: VarKind::Let,
                    name: arr_name.clone(),
                    init: Some(iterable.clone()),
                });
                self.compile_stmt(&Stmt::VarDecl {
                    kind: VarKind::Let,
                    name: idx_name.clone(),
                    init: Some(Expr::Number(0.0)),
                });

                let loop_cond = Expr::Binary {
                    op: BinaryOp::Lt,
                    left: Box::new(Expr::Ident(idx_name.clone())),
                    right: Box::new(Expr::Member {
                        object: Box::new(Expr::Ident(arr_name.clone())),
                        property: Box::new(Expr::String("length".to_string())),
                        computed: false,
                    }),
                };
                let loop_update = Expr::Update {
                    name: idx_name.clone(),
                    increment: true,
                    prefix: false,
                };
                let bind_stmt = Stmt::VarDecl {
                    kind: *kind,
                    name: binding.clone(),
                    init: Some(Expr::Member {
                        object: Box::new(Expr::Ident(arr_name)),
                        property: Box::new(Expr::Ident(idx_name)),
                        computed: true,
                    }),
                };
                let full_body = Stmt::Block(vec![bind_stmt, (*body.clone())]);
                self.compile_stmt(&Stmt::For {
                    init: None,
                    cond: Some(loop_cond),
                    update: Some(loop_update),
                    body: Box::new(full_body),
                });
            }
            Stmt::FunctionDecl { name, params, body } => {
                let proto = Rc::new(Self::compile_function(
                    Some(name.clone()),
                    params.clone(),
                    body,
                ));
                let idx = self.chunk.add_const(Constant::Function(proto));
                self.chunk.emit(OpCode::MakeClosure(idx));
                self.chunk.emit(OpCode::DefineVar(name.clone()));
            }
            Stmt::Return(expr) => {
                if let Some(e) = expr {
                    self.compile_expr(e);
                } else {
                    self.chunk.emit(OpCode::LoadUndefined);
                }
                self.chunk.emit(OpCode::Return);
            }
            Stmt::Break => {
                let j = self.chunk.emit(OpCode::Jump(0));
                if let Some(ctx) = self.loops.last_mut() {
                    ctx.break_jumps.push(j);
                }
            }
            Stmt::Continue => {
                let j = self.chunk.emit(OpCode::Jump(0));
                if let Some(ctx) = self.loops.last_mut() {
                    ctx.continue_jumps.push(j);
                }
            }
            Stmt::Throw(expr) => {
                self.compile_expr(expr);
                self.chunk.emit(OpCode::Throw);
            }
            Stmt::TryCatch {
                try_block,
                catch_param,
                catch_block,
            } => {
                let push_try = self.chunk.emit(OpCode::PushTry(0));
                for s in try_block {
                    self.compile_stmt(s);
                }
                self.chunk.emit(OpCode::PopTry);
                let skip_catch = self.chunk.emit(OpCode::Jump(0));

                let catch_start = self.chunk.code.len();
                self.patch_jump(push_try, catch_start);
                if let Some(param) = catch_param {
                    self.chunk.emit(OpCode::DefineVar(param.clone()));
                } else {
                    self.chunk.emit(OpCode::Pop);
                }
                for s in catch_block {
                    self.compile_stmt(s);
                }
                self.patch_jump(skip_catch, self.chunk.code.len());
            }
        }
    }

    fn compile_expr(&mut self, expr: &Expr) {
        match expr {
            Expr::Number(n) => {
                let idx = self.chunk.add_const(Constant::Number(*n));
                self.chunk.emit(OpCode::LoadConst(idx));
            }
            Expr::String(s) => {
                let idx = self.chunk.add_const(Constant::String(s.clone()));
                self.chunk.emit(OpCode::LoadConst(idx));
            }
            Expr::Bool(true) => {
                self.chunk.emit(OpCode::LoadTrue);
            }
            Expr::Bool(false) => {
                self.chunk.emit(OpCode::LoadFalse);
            }
            Expr::Null => {
                self.chunk.emit(OpCode::LoadNull);
            }
            Expr::Undefined => {
                self.chunk.emit(OpCode::LoadUndefined);
            }
            Expr::Ident(name) => {
                self.chunk.emit(OpCode::GetVar(name.clone()));
            }
            Expr::Array(items) => {
                for item in items {
                    self.compile_expr(item);
                }
                self.chunk.emit(OpCode::MakeArray(items.len()));
            }
            Expr::Object(entries) => {
                for (k, v) in entries {
                    let idx = self.chunk.add_const(Constant::String(k.clone()));
                    self.chunk.emit(OpCode::LoadConst(idx));
                    self.compile_expr(v);
                }
                self.chunk.emit(OpCode::MakeObject(entries.len()));
            }
            Expr::Unary { op, expr } => {
                self.compile_expr(expr);
                match op {
                    UnaryOp::Neg => {
                        self.chunk.emit(OpCode::Neg);
                    }
                    UnaryOp::Not => {
                        self.chunk.emit(OpCode::Not);
                    }
                    UnaryOp::Typeof => {
                        self.chunk.emit(OpCode::Typeof);
                    }
                }
            }
            Expr::Binary { op, left, right } => match op {
                BinaryOp::And => {
                    self.compile_expr(left);
                    self.chunk.emit(OpCode::Dup);
                    let j = self.chunk.emit(OpCode::JumpIfFalse(0));
                    self.chunk.emit(OpCode::Pop);
                    self.compile_expr(right);
                    self.patch_jump(j, self.chunk.code.len());
                }
                BinaryOp::Or => {
                    self.compile_expr(left);
                    self.chunk.emit(OpCode::Dup);
                    let j = self.chunk.emit(OpCode::JumpIfTrue(0));
                    self.chunk.emit(OpCode::Pop);
                    self.compile_expr(right);
                    self.patch_jump(j, self.chunk.code.len());
                }
                BinaryOp::Nullish => {
                    self.compile_expr(left);
                    self.chunk.emit(OpCode::Dup);
                    let j = self.chunk.emit(OpCode::JumpIfNotNullish(0));
                    self.chunk.emit(OpCode::Pop);
                    self.compile_expr(right);
                    self.patch_jump(j, self.chunk.code.len());
                }
                _ => {
                    self.compile_expr(left);
                    self.compile_expr(right);
                    let code = match op {
                        BinaryOp::Add => OpCode::Add,
                        BinaryOp::Sub => OpCode::Sub,
                        BinaryOp::Mul => OpCode::Mul,
                        BinaryOp::Div => OpCode::Div,
                        BinaryOp::Mod => OpCode::Mod,
                        BinaryOp::Eq => OpCode::Eq,
                        BinaryOp::Neq => OpCode::Neq,
                        BinaryOp::StrictEq => OpCode::StrictEq,
                        BinaryOp::StrictNeq => OpCode::StrictNeq,
                        BinaryOp::Lt => OpCode::Lt,
                        BinaryOp::Le => OpCode::Le,
                        BinaryOp::Gt => OpCode::Gt,
                        BinaryOp::Ge => OpCode::Ge,
                        BinaryOp::And | BinaryOp::Or | BinaryOp::Nullish => unreachable!(),
                    };
                    self.chunk.emit(code);
                }
            },
            Expr::Ternary {
                cond,
                then_branch,
                else_branch,
            } => {
                self.compile_expr(cond);
                let j_else = self.chunk.emit(OpCode::JumpIfFalse(0));
                self.compile_expr(then_branch);
                let j_end = self.chunk.emit(OpCode::Jump(0));
                self.patch_jump(j_else, self.chunk.code.len());
                self.compile_expr(else_branch);
                self.patch_jump(j_end, self.chunk.code.len());
            }
            Expr::Assign { name, value } => {
                self.compile_expr(value);
                self.chunk.emit(OpCode::Dup);
                self.chunk.emit(OpCode::SetVar(name.clone()));
            }
            Expr::AssignMember {
                object,
                property,
                value,
            } => {
                self.compile_expr(object);
                self.compile_expr(property);
                self.compile_expr(value);
                self.chunk.emit(OpCode::SetProp);
            }
            Expr::Update {
                name,
                increment,
                prefix,
            } => {
                self.chunk.emit(OpCode::GetVar(name.clone()));
                if !*prefix {
                    self.chunk.emit(OpCode::Dup);
                }
                let one = self.chunk.add_const(Constant::Number(1.0));
                self.chunk.emit(OpCode::LoadConst(one));
                if *increment {
                    self.chunk.emit(OpCode::Add);
                } else {
                    self.chunk.emit(OpCode::Sub);
                }
                if *prefix {
                    self.chunk.emit(OpCode::Dup);
                }
                self.chunk.emit(OpCode::SetVar(name.clone()));
            }
            Expr::Member {
                object, property, ..
            } => {
                self.compile_expr(object);
                self.compile_expr(property);
                self.chunk.emit(OpCode::GetProp);
            }
            Expr::Call { callee, args } => {
                // Conserver le récepteur si c'est un appel de méthode `obj.method(...)`
                if let Expr::Member {
                    object, property, ..
                } = callee.as_ref()
                {
                    // On empile `(obj, method_name, arg0, ...)` via un marqueur ou on résout simplement:
                    // ici on empile la méthode résolue et on gère les méthodes natives sur receiver via BoundMethod si besoin.
                    self.compile_expr(object);
                    self.compile_expr(property);
                    self.chunk.emit(OpCode::GetProp);
                } else {
                    self.compile_expr(callee);
                }
                for a in args {
                    self.compile_expr(a);
                }
                self.chunk.emit(OpCode::Call(args.len()));
            }
            Expr::Function { name, params, body } => {
                let proto = Rc::new(Self::compile_function(name.clone(), params.clone(), body));
                let idx = self.chunk.add_const(Constant::Function(proto));
                self.chunk.emit(OpCode::MakeClosure(idx));
            }
        }
    }
}

#[derive(Clone)]
struct CallFrame {
    proto: Rc<FunctionProto>,
    ip: usize,
    env: GcRef,
    base_stack: usize,
}

#[derive(Clone)]
enum NativeTarget {
    ConsoleLog,
    MathFn(&'static str),
    PromiseResolve,
    QueueMicrotask,
    ArrayMethod(GcRef, String),
    StringMethod(String, String),
    PromiseThen(GcRef),
    DomMethod(NodeId, String),
    HostFn(String),
}

/// Machine virtuelle Bytecode ECMAScript avec Garbage Collector Mark-and-Sweep.
pub struct Vm {
    pub heap: GcHeap,
    pub global_env: GcRef,
    stack: Vec<JsValue>,
    frames: Vec<CallFrame>,
    try_handlers: Vec<(usize, usize)>, // (frame_idx, target_ip)
    natives: Vec<NativeTarget>,
    pub microtasks: VecDeque<(JsValue, Vec<JsValue>)>,
    pub console_output: Vec<String>,
    pub max_steps: Option<usize>,
    pub max_heap_objects: Option<usize>,
    steps_executed: usize,
}

impl Default for Vm {
    fn default() -> Self {
        Self::new()
    }
}

impl Vm {
    pub fn new() -> Self {
        let mut heap = GcHeap::new();
        let global_env = heap.alloc(HeapObject::Env {
            vars: HashMap::new(),
            parent: None,
        });
        let mut vm = Self {
            heap,
            global_env,
            stack: Vec::new(),
            frames: Vec::new(),
            try_handlers: Vec::new(),
            natives: Vec::new(),
            microtasks: VecDeque::new(),
            console_output: Vec::new(),
            max_steps: None,
            max_heap_objects: None,
            steps_executed: 0,
        };
        vm.install_builtins();
        vm
    }

    fn alloc_native(&mut self, target: NativeTarget) -> JsValue {
        let id = self.natives.len();
        self.natives.push(target);
        JsValue::NativeFn(NativeFnId(id))
    }

    fn install_builtins(&mut self) {
        let log_fn = self.alloc_native(NativeTarget::ConsoleLog);
        let mut console_map = HashMap::new();
        console_map.insert("log".to_string(), log_fn);
        let console_ref = self.heap.alloc(HeapObject::Object(console_map));
        self.define_global("console", JsValue::Object(console_ref));

        let mut math_map = HashMap::new();
        for name in ["floor", "ceil", "round", "abs", "max", "min", "sqrt"] {
            let f = self.alloc_native(NativeTarget::MathFn(name));
            math_map.insert(name.to_string(), f);
        }
        math_map.insert("PI".to_string(), JsValue::Number(std::f64::consts::PI));
        let math_ref = self.heap.alloc(HeapObject::Object(math_map));
        self.define_global("Math", JsValue::Object(math_ref));

        let promise_resolve = self.alloc_native(NativeTarget::PromiseResolve);
        let mut promise_map = HashMap::new();
        promise_map.insert("resolve".to_string(), promise_resolve);
        let promise_ref = self.heap.alloc(HeapObject::Object(promise_map));
        self.define_global("Promise", JsValue::Object(promise_ref));

        let qm = self.alloc_native(NativeTarget::QueueMicrotask);
        self.define_global("queueMicrotask", qm);
    }

    pub fn define_global(&mut self, name: &str, val: JsValue) {
        if let Some(HeapObject::Env { vars, .. }) = self.heap.get_mut(self.global_env) {
            vars.insert(name.to_string(), val);
        }
    }

    pub fn register_host_fn(&mut self, name: &str) {
        let f = self.alloc_native(NativeTarget::HostFn(name.to_string()));
        self.define_global(name, f);
    }

    pub fn get_global(&self, name: &str) -> Option<JsValue> {
        if let Some(HeapObject::Env { vars, .. }) = self.heap.get(self.global_env) {
            vars.get(name).cloned()
        } else {
            None
        }
    }

    /// Lance un cycle de Garbage Collection Mark-and-Sweep sur le tas de la VM.
    pub fn collect_garbage(&mut self) -> usize {
        let mut root_values = self.stack.clone();
        for (cb, args) in &self.microtasks {
            root_values.push(cb.clone());
            root_values.extend(args.iter().cloned());
        }
        let mut root_refs = vec![self.global_env];
        for f in &self.frames {
            root_refs.push(f.env);
        }
        self.heap.collect_garbage(&root_values, &root_refs)
    }

    /// Compile et exécute un `Program` complet.
    pub fn execute(
        &mut self,
        program: &Program,
        host: &mut dyn HostBridge,
    ) -> Result<JsValue, String> {
        self.steps_executed = 0;
        let proto = Rc::new(Compiler::compile_program(program));
        self.frames.push(CallFrame {
            proto,
            ip: 0,
            env: self.global_env,
            base_stack: self.stack.len(),
        });
        let result = self.run_loop(0, host)?;
        self.drain_microtasks(host)?;
        Ok(result)
    }

    /// Appelle une `JsValue` (closure ou fonction native) avec des arguments.
    pub fn call_value(
        &mut self,
        callee: JsValue,
        args: Vec<JsValue>,
        host: &mut dyn HostBridge,
    ) -> Result<JsValue, String> {
        let target_depth = self.frames.len();
        self.invoke(callee, args, host)?;
        if self.frames.len() > target_depth {
            self.run_loop(target_depth, host)
        } else {
            Ok(self.stack.pop().unwrap_or(JsValue::Undefined))
        }
    }

    pub fn drain_microtasks(&mut self, host: &mut dyn HostBridge) -> Result<(), String> {
        while let Some((cb, args)) = self.microtasks.pop_front() {
            let _ = self.call_value(cb, args, host)?;
        }
        Ok(())
    }

    fn run_loop(
        &mut self,
        stop_depth: usize,
        host: &mut dyn HostBridge,
    ) -> Result<JsValue, String> {
        while self.frames.len() > stop_depth {
            self.steps_executed += 1;
            if let Some(limit) = self.max_steps
                && self.steps_executed > limit
            {
                return Err("limite d'instructions VM dépassée".to_string());
            }
            if let Some(max_obj) = self.max_heap_objects
                && self.heap.live_objects() > max_obj
            {
                return Err("limite d'objets tas VM dépassée".to_string());
            }
            if self.heap.should_collect() {
                self.collect_garbage();
            }

            let frame_idx = self.frames.len() - 1;
            let op = {
                let frame = &mut self.frames[frame_idx];
                if frame.ip >= frame.proto.chunk.code.len() {
                    OpCode::Return
                } else {
                    let op = frame.proto.chunk.code[frame.ip].clone();
                    frame.ip += 1;
                    op
                }
            };

            let step_res: Result<(), String> = (|| match op {
                OpCode::LoadConst(idx) => {
                    let c = self.frames[frame_idx].proto.chunk.constants[idx].clone();
                    match c {
                        Constant::Number(n) => self.stack.push(JsValue::Number(n)),
                        Constant::String(s) => self.stack.push(JsValue::String(s)),
                        Constant::Function(_) => return Err("constante fonction inattendue".into()),
                    }
                    Ok(())
                }
                OpCode::LoadUndefined => {
                    self.stack.push(JsValue::Undefined);
                    Ok(())
                }
                OpCode::LoadNull => {
                    self.stack.push(JsValue::Null);
                    Ok(())
                }
                OpCode::LoadTrue => {
                    self.stack.push(JsValue::Bool(true));
                    Ok(())
                }
                OpCode::LoadFalse => {
                    self.stack.push(JsValue::Bool(false));
                    Ok(())
                }
                OpCode::Pop => {
                    self.stack.pop();
                    Ok(())
                }
                OpCode::Dup => {
                    let top = self.stack.last().cloned().unwrap_or(JsValue::Undefined);
                    self.stack.push(top);
                    Ok(())
                }
                OpCode::DefineVar(name) => {
                    let val = self.stack.pop().unwrap_or(JsValue::Undefined);
                    let env = self.frames[frame_idx].env;
                    if let Some(HeapObject::Env { vars, .. }) = self.heap.get_mut(env) {
                        vars.insert(name, val);
                    }
                    Ok(())
                }
                OpCode::GetVar(name) => {
                    let env = self.frames[frame_idx].env;
                    let val = self.lookup_var(env, &name).unwrap_or(JsValue::Undefined);
                    self.stack.push(val);
                    Ok(())
                }
                OpCode::SetVar(name) => {
                    let val = self.stack.pop().unwrap_or(JsValue::Undefined);
                    let env = self.frames[frame_idx].env;
                    self.assign_var(env, &name, val);
                    Ok(())
                }
                OpCode::Add => {
                    let b = self.stack.pop().unwrap_or(JsValue::Undefined);
                    let a = self.stack.pop().unwrap_or(JsValue::Undefined);
                    if matches!(a, JsValue::String(_)) || matches!(b, JsValue::String(_)) {
                        let sa = a.to_js_string();
                        let sb = b.to_js_string();
                        if sa.len() + sb.len() > 1_048_576 {
                            return Err("chaîne JS trop longue".to_string());
                        }
                        self.stack.push(JsValue::String(format!("{sa}{sb}")));
                    } else {
                        self.stack
                            .push(JsValue::Number(a.to_number() + b.to_number()));
                    }
                    Ok(())
                }
                OpCode::Sub => {
                    let b = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    let a = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    self.stack.push(JsValue::Number(a - b));
                    Ok(())
                }
                OpCode::Mul => {
                    let b = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    let a = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    self.stack.push(JsValue::Number(a * b));
                    Ok(())
                }
                OpCode::Div => {
                    let b = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    let a = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    self.stack.push(JsValue::Number(a / b));
                    Ok(())
                }
                OpCode::Mod => {
                    let b = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    let a = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    self.stack.push(JsValue::Number(a % b));
                    Ok(())
                }
                OpCode::Neg => {
                    let a = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    self.stack.push(JsValue::Number(-a));
                    Ok(())
                }
                OpCode::Not => {
                    let a = self.stack.pop().unwrap_or(JsValue::Undefined).is_truthy();
                    self.stack.push(JsValue::Bool(!a));
                    Ok(())
                }
                OpCode::Typeof => {
                    let a = self.stack.pop().unwrap_or(JsValue::Undefined);
                    let t = a.type_of(&self.heap).to_string();
                    self.stack.push(JsValue::String(t));
                    Ok(())
                }
                OpCode::StrictEq | OpCode::Eq => {
                    let b = self.stack.pop().unwrap_or(JsValue::Undefined);
                    let a = self.stack.pop().unwrap_or(JsValue::Undefined);
                    let eq = if matches!(op, OpCode::StrictEq) {
                        strict_eq(&a, &b)
                    } else {
                        loose_eq(&a, &b)
                    };
                    self.stack.push(JsValue::Bool(eq));
                    Ok(())
                }
                OpCode::StrictNeq | OpCode::Neq => {
                    let b = self.stack.pop().unwrap_or(JsValue::Undefined);
                    let a = self.stack.pop().unwrap_or(JsValue::Undefined);
                    let eq = if matches!(op, OpCode::StrictNeq) {
                        strict_eq(&a, &b)
                    } else {
                        loose_eq(&a, &b)
                    };
                    self.stack.push(JsValue::Bool(!eq));
                    Ok(())
                }
                OpCode::Lt => {
                    let b = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    let a = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    self.stack.push(JsValue::Bool(a < b));
                    Ok(())
                }
                OpCode::Le => {
                    let b = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    let a = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    self.stack.push(JsValue::Bool(a <= b));
                    Ok(())
                }
                OpCode::Gt => {
                    let b = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    let a = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    self.stack.push(JsValue::Bool(a > b));
                    Ok(())
                }
                OpCode::Ge => {
                    let b = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    let a = self.stack.pop().unwrap_or(JsValue::Undefined).to_number();
                    self.stack.push(JsValue::Bool(a >= b));
                    Ok(())
                }
                OpCode::Jump(target) => {
                    self.frames[frame_idx].ip = target;
                    Ok(())
                }
                OpCode::JumpIfFalse(target) => {
                    let cond = self.stack.pop().unwrap_or(JsValue::Undefined).is_truthy();
                    if !cond {
                        self.frames[frame_idx].ip = target;
                    }
                    Ok(())
                }
                OpCode::JumpIfTrue(target) => {
                    let cond = self.stack.pop().unwrap_or(JsValue::Undefined).is_truthy();
                    if cond {
                        self.frames[frame_idx].ip = target;
                    }
                    Ok(())
                }
                OpCode::JumpIfNotNullish(target) => {
                    let val = self.stack.pop().unwrap_or(JsValue::Undefined);
                    if !val.is_nullish() {
                        self.frames[frame_idx].ip = target;
                    }
                    Ok(())
                }
                OpCode::MakeArray(len) => {
                    let start = self.stack.len().saturating_sub(len);
                    let items = self.stack.split_off(start);
                    let r = self.heap.alloc(HeapObject::Array(items));
                    self.stack.push(JsValue::Object(r));
                    Ok(())
                }
                OpCode::MakeObject(len) => {
                    let mut map = HashMap::new();
                    let start = self.stack.len().saturating_sub(len * 2);
                    let flat = self.stack.split_off(start);
                    for [k, v] in flat.as_chunks::<2>().0 {
                        map.insert(k.to_js_string(), v.clone());
                    }
                    let r = self.heap.alloc(HeapObject::Object(map));
                    self.stack.push(JsValue::Object(r));
                    Ok(())
                }
                OpCode::GetProp => {
                    let prop = self.stack.pop().unwrap_or(JsValue::Undefined);
                    let obj = self.stack.pop().unwrap_or(JsValue::Undefined);
                    let val = self.get_property(obj, prop, host)?;
                    self.stack.push(val);
                    Ok(())
                }
                OpCode::SetProp => {
                    let val = self.stack.pop().unwrap_or(JsValue::Undefined);
                    let prop = self.stack.pop().unwrap_or(JsValue::Undefined);
                    let obj = self.stack.pop().unwrap_or(JsValue::Undefined);
                    self.set_property(obj, prop, val.clone(), host)?;
                    self.stack.push(val);
                    Ok(())
                }
                OpCode::MakeClosure(idx) => {
                    let Constant::Function(proto) =
                        self.frames[frame_idx].proto.chunk.constants[idx].clone()
                    else {
                        return Err("constante closure invalide".into());
                    };
                    let env = self.frames[frame_idx].env;
                    let r = self.heap.alloc(HeapObject::Closure { proto, env });
                    self.stack.push(JsValue::Object(r));
                    Ok(())
                }
                OpCode::Call(argc) => {
                    let start = self.stack.len().saturating_sub(argc);
                    let args = self.stack.split_off(start);
                    let callee = self.stack.pop().unwrap_or(JsValue::Undefined);
                    self.invoke(callee, args, host)
                }
                OpCode::Return => {
                    let ret = self.stack.pop().unwrap_or(JsValue::Undefined);
                    let frame = self.frames.pop().unwrap();
                    self.stack.truncate(frame.base_stack);
                    self.stack.push(ret);
                    Ok(())
                }
                OpCode::PushTry(target) => {
                    self.try_handlers.push((frame_idx, target));
                    Ok(())
                }
                OpCode::PopTry => {
                    self.try_handlers.pop();
                    Ok(())
                }
                OpCode::Throw => {
                    let err_val = self.stack.pop().unwrap_or(JsValue::Undefined);
                    Err(err_val.to_js_string())
                }
            })();

            if let Err(err_msg) = step_res {
                if let Some((handler_frame, target_ip)) = self.try_handlers.pop() {
                    while self.frames.len() - 1 > handler_frame {
                        let f = self.frames.pop().unwrap();
                        self.stack.truncate(f.base_stack);
                    }
                    self.frames[handler_frame].ip = target_ip;
                    self.stack.push(JsValue::String(err_msg));
                } else {
                    return Err(err_msg);
                }
            }
        }
        Ok(self.stack.pop().unwrap_or(JsValue::Undefined))
    }

    fn lookup_var(&self, mut env: GcRef, name: &str) -> Option<JsValue> {
        loop {
            match self.heap.get(env) {
                Some(HeapObject::Env { vars, parent }) => {
                    if let Some(v) = vars.get(name) {
                        return Some(v.clone());
                    }
                    env = (*parent)?;
                }
                _ => return None,
            }
        }
    }

    fn assign_var(&mut self, mut env: GcRef, name: &str, val: JsValue) {
        loop {
            let parent_opt = match self.heap.get_mut(env) {
                Some(HeapObject::Env { vars, parent }) => {
                    if let Some(slot) = vars.get_mut(name) {
                        *slot = val;
                        return;
                    }
                    *parent
                }
                _ => None,
            };
            let Some(p) = parent_opt else {
                break;
            };
            env = p;
        }
        if let Some(HeapObject::Env { vars, .. }) = self.heap.get_mut(self.global_env) {
            vars.insert(name.to_string(), val);
        }
    }

    fn get_property(
        &mut self,
        obj: JsValue,
        prop: JsValue,
        host: &mut dyn HostBridge,
    ) -> Result<JsValue, String> {
        let key = prop.to_js_string();
        match obj {
            JsValue::DomNode(node_id) => {
                if matches!(
                    key.as_str(),
                    "getAttribute"
                        | "setAttribute"
                        | "appendChild"
                        | "addEventListener"
                        | "querySelector"
                ) {
                    return Ok(self.alloc_native(NativeTarget::DomMethod(node_id, key)));
                }
                host.get_dom_property(node_id, &key, self)
            }
            JsValue::String(s) => match key.as_str() {
                "length" => Ok(JsValue::Number(s.chars().count() as f64)),
                "toUpperCase" | "toLowerCase" | "trim" | "includes" => {
                    Ok(self.alloc_native(NativeTarget::StringMethod(s, key)))
                }
                _ => Ok(JsValue::Undefined),
            },
            JsValue::Object(r) => match self.heap.get(r).cloned() {
                Some(HeapObject::Object(map)) => {
                    Ok(map.get(&key).cloned().unwrap_or(JsValue::Undefined))
                }
                Some(HeapObject::Array(items)) => {
                    if key == "length" {
                        return Ok(JsValue::Number(items.len() as f64));
                    }
                    if let Ok(idx) = key.parse::<usize>() {
                        return Ok(items.get(idx).cloned().unwrap_or(JsValue::Undefined));
                    }
                    if matches!(key.as_str(), "push" | "pop" | "join" | "map" | "filter") {
                        return Ok(self.alloc_native(NativeTarget::ArrayMethod(r, key)));
                    }
                    Ok(JsValue::Undefined)
                }
                Some(HeapObject::Promise { .. }) => {
                    if key == "then" {
                        return Ok(self.alloc_native(NativeTarget::PromiseThen(r)));
                    }
                    Ok(JsValue::Undefined)
                }
                _ => Ok(JsValue::Undefined),
            },
            _ => Ok(JsValue::Undefined),
        }
    }

    fn set_property(
        &mut self,
        obj: JsValue,
        prop: JsValue,
        val: JsValue,
        host: &mut dyn HostBridge,
    ) -> Result<(), String> {
        let key = prop.to_js_string();
        match obj {
            JsValue::DomNode(node_id) => host.set_dom_property(node_id, &key, val, self),
            JsValue::Object(r) => {
                match self.heap.get_mut(r) {
                    Some(HeapObject::Object(map)) => {
                        map.insert(key, val);
                    }
                    Some(HeapObject::Array(items)) => {
                        if let Ok(idx) = key.parse::<usize>() {
                            if idx >= 65_536 {
                                return Err("index de tableau trop grand".to_string());
                            }
                            if idx >= items.len() {
                                items.resize(idx + 1, JsValue::Undefined);
                            }
                            items[idx] = val;
                        }
                    }
                    _ => {}
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn invoke(
        &mut self,
        callee: JsValue,
        args: Vec<JsValue>,
        host: &mut dyn HostBridge,
    ) -> Result<(), String> {
        match callee {
            JsValue::Object(r) => {
                let Some(HeapObject::Closure { proto, env }) = self.heap.get(r).cloned() else {
                    return Err("la valeur n'est pas appelable".to_string());
                };
                let mut vars = HashMap::new();
                for (i, param) in proto.params.iter().enumerate() {
                    vars.insert(
                        param.clone(),
                        args.get(i).cloned().unwrap_or(JsValue::Undefined),
                    );
                }
                let call_env = self.heap.alloc(HeapObject::Env {
                    vars,
                    parent: Some(env),
                });
                self.frames.push(CallFrame {
                    proto,
                    ip: 0,
                    env: call_env,
                    base_stack: self.stack.len(),
                });
                Ok(())
            }
            JsValue::NativeFn(NativeFnId(id)) => {
                let target = self.natives[id].clone();
                let res = self.exec_native(target, args, host)?;
                self.stack.push(res);
                Ok(())
            }
            other => Err(format!("'{}' n'est pas une fonction", other.to_js_string())),
        }
    }

    fn exec_native(
        &mut self,
        target: NativeTarget,
        args: Vec<JsValue>,
        host: &mut dyn HostBridge,
    ) -> Result<JsValue, String> {
        match target {
            NativeTarget::ConsoleLog => {
                let line = args
                    .iter()
                    .map(JsValue::to_js_string)
                    .collect::<Vec<_>>()
                    .join(" ");
                self.console_output.push(line);
                Ok(JsValue::Undefined)
            }
            NativeTarget::MathFn(name) => {
                let first = args.first().map_or(f64::NAN, JsValue::to_number);
                let val = match name {
                    "floor" => first.floor(),
                    "ceil" => first.ceil(),
                    "round" => first.round(),
                    "abs" => first.abs(),
                    "sqrt" => first.sqrt(),
                    "max" => args
                        .iter()
                        .map(JsValue::to_number)
                        .fold(f64::NEG_INFINITY, f64::max),
                    "min" => args
                        .iter()
                        .map(JsValue::to_number)
                        .fold(f64::INFINITY, f64::min),
                    _ => f64::NAN,
                };
                Ok(JsValue::Number(val))
            }
            NativeTarget::PromiseResolve => {
                let val = args.into_iter().next().unwrap_or(JsValue::Undefined);
                let p = self.heap.alloc(HeapObject::Promise {
                    state: PromiseState::Fulfilled(val),
                    then_callbacks: Vec::new(),
                });
                Ok(JsValue::Object(p))
            }
            NativeTarget::QueueMicrotask => {
                if let Some(cb) = args.into_iter().next() {
                    self.microtasks.push_back((cb, Vec::new()));
                }
                Ok(JsValue::Undefined)
            }
            NativeTarget::PromiseThen(r) => {
                let cb = args.into_iter().next().unwrap_or(JsValue::Undefined);
                if let Some(HeapObject::Promise { state, .. }) = self.heap.get(r).cloned()
                    && let PromiseState::Fulfilled(val) = state
                {
                    self.microtasks.push_back((cb, vec![val]));
                }
                Ok(JsValue::Object(r))
            }
            NativeTarget::StringMethod(s, method) => match method.as_str() {
                "toUpperCase" => Ok(JsValue::String(s.to_uppercase())),
                "toLowerCase" => Ok(JsValue::String(s.to_lowercase())),
                "trim" => Ok(JsValue::String(s.trim().to_string())),
                "includes" => {
                    let sub = args.first().map_or(String::new(), JsValue::to_js_string);
                    Ok(JsValue::Bool(s.contains(&sub)))
                }
                _ => Ok(JsValue::Undefined),
            },
            NativeTarget::ArrayMethod(r, method) => match method.as_str() {
                "push" => {
                    let len = if let Some(HeapObject::Array(items)) = self.heap.get_mut(r) {
                        items.extend(args);
                        items.len()
                    } else {
                        0
                    };
                    Ok(JsValue::Number(len as f64))
                }
                "pop" => {
                    let v = if let Some(HeapObject::Array(items)) = self.heap.get_mut(r) {
                        items.pop().unwrap_or(JsValue::Undefined)
                    } else {
                        JsValue::Undefined
                    };
                    Ok(v)
                }
                "join" => {
                    let sep = args.first().map_or(",".to_string(), JsValue::to_js_string);
                    let joined = if let Some(HeapObject::Array(items)) = self.heap.get(r) {
                        items
                            .iter()
                            .map(JsValue::to_js_string)
                            .collect::<Vec<_>>()
                            .join(&sep)
                    } else {
                        String::new()
                    };
                    Ok(JsValue::String(joined))
                }
                "map" => {
                    let cb = args.into_iter().next().unwrap_or(JsValue::Undefined);
                    let items = match self.heap.get(r) {
                        Some(HeapObject::Array(v)) => v.clone(),
                        _ => Vec::new(),
                    };
                    let mut mapped = Vec::with_capacity(items.len());
                    for (idx, item) in items.into_iter().enumerate() {
                        let out = self.call_value(
                            cb.clone(),
                            vec![item, JsValue::Number(idx as f64)],
                            host,
                        )?;
                        mapped.push(out);
                    }
                    let new_arr = self.heap.alloc(HeapObject::Array(mapped));
                    Ok(JsValue::Object(new_arr))
                }
                "filter" => {
                    let cb = args.into_iter().next().unwrap_or(JsValue::Undefined);
                    let items = match self.heap.get(r) {
                        Some(HeapObject::Array(v)) => v.clone(),
                        _ => Vec::new(),
                    };
                    let mut filtered = Vec::new();
                    for (idx, item) in items.into_iter().enumerate() {
                        let keep = self.call_value(
                            cb.clone(),
                            vec![item.clone(), JsValue::Number(idx as f64)],
                            host,
                        )?;
                        if keep.is_truthy() {
                            filtered.push(item);
                        }
                    }
                    let new_arr = self.heap.alloc(HeapObject::Array(filtered));
                    Ok(JsValue::Object(new_arr))
                }
                _ => Ok(JsValue::Undefined),
            },
            NativeTarget::DomMethod(node_id, method) => {
                host.call_dom_method(node_id, &method, args, self)
            }
            NativeTarget::HostFn(name) => host.call_host_fn(&name, args, self),
        }
    }
}

fn strict_eq(a: &JsValue, b: &JsValue) -> bool {
    match (a, b) {
        (JsValue::Undefined, JsValue::Undefined) | (JsValue::Null, JsValue::Null) => true,
        (JsValue::Bool(x), JsValue::Bool(y)) => x == y,
        (JsValue::Number(x), JsValue::Number(y)) => x == y,
        (JsValue::String(x), JsValue::String(y)) => x == y,
        (JsValue::Object(x), JsValue::Object(y)) => x == y,
        (JsValue::DomNode(x), JsValue::DomNode(y)) => x == y,
        _ => false,
    }
}

fn loose_eq(a: &JsValue, b: &JsValue) -> bool {
    if strict_eq(a, b) {
        return true;
    }
    match (a, b) {
        (JsValue::Null, JsValue::Undefined) | (JsValue::Undefined, JsValue::Null) => true,
        (JsValue::Number(n), JsValue::String(s)) | (JsValue::String(s), JsValue::Number(n)) => {
            *n == s.trim().parse::<f64>().unwrap_or(f64::NAN)
        }
        (JsValue::Bool(flag), other) | (other, JsValue::Bool(flag)) => {
            let num = if *flag { 1.0 } else { 0.0 };
            loose_eq(&JsValue::Number(num), other)
        }
        _ => false,
    }
}
