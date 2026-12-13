use std::collections::HashMap;
use std::fmt;
use std::rc::Rc;

use crate::dom::NodeId;

/// Référence vers un objet alloué sur le tas géré par le Garbage Collector.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct GcRef(pub usize);

/// Identifiant d'une fonction native Rust exposée au moteur JS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NativeFnId(pub usize);

/// Instructions du bytecode de la VM Scarlet (`LibJS`).
#[derive(Debug, Clone, PartialEq)]
pub enum OpCode {
    LoadConst(usize),
    LoadUndefined,
    LoadNull,
    LoadTrue,
    LoadFalse,
    Pop,
    Dup,

    DefineVar(String),
    GetVar(String),
    SetVar(String),

    Add,
    Sub,
    Mul,
    Div,
    Mod,
    ToNum,
    Neg,
    Not,
    Typeof,

    Eq,
    Neq,
    StrictEq,
    StrictNeq,
    Lt,
    Le,
    Gt,
    Ge,
    In,
    Instanceof,

    Jump(usize),
    JumpIfFalse(usize),
    JumpIfTrue(usize),
    JumpIfNotNullish(usize),

    MakeArray(usize),
    ArrayPush,
    ArrayExtend,
    MakeObject(usize),
    GetProp,
    SetProp,

    MakeClosure(usize),
    Call(usize),
    CallSpread,
    Return,

    PushTry(usize),
    PopTry,
    Throw,
}

/// Constante stockée dans un `Chunk` de bytecode.
#[derive(Debug, Clone, PartialEq)]
pub enum Constant {
    Number(f64),
    String(String),
    Function(Rc<FunctionProto>),
}

/// Prototype compilé d'une fonction JS.
#[derive(Debug, Clone, PartialEq)]
pub struct FunctionProto {
    pub name: Option<String>,
    pub params: Vec<String>,
    pub rest_param: Option<String>,
    pub chunk: Chunk,
}

/// Bloc de bytecode compilé + table des constantes.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Chunk {
    pub code: Vec<OpCode>,
    pub constants: Vec<Constant>,
}

impl Chunk {
    pub fn add_const(&mut self, c: Constant) -> usize {
        self.constants.push(c);
        self.constants.len() - 1
    }

    pub fn emit(&mut self, op: OpCode) -> usize {
        self.code.push(op);
        self.code.len() - 1
    }
}

/// Valeur ECMAScript manipulée sur la pile de la VM.
#[derive(Debug, Clone, PartialEq)]
pub enum JsValue {
    Undefined,
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Object(GcRef),
    DomNode(NodeId),
    NativeFn(NativeFnId),
}

impl JsValue {
    pub fn is_truthy(&self) -> bool {
        match self {
            JsValue::Undefined | JsValue::Null => false,
            JsValue::Bool(b) => *b,
            JsValue::Number(n) => *n != 0.0 && !n.is_nan(),
            JsValue::String(s) => !s.is_empty(),
            JsValue::Object(_) | JsValue::DomNode(_) | JsValue::NativeFn(_) => true,
        }
    }

    pub fn is_nullish(&self) -> bool {
        matches!(self, JsValue::Null | JsValue::Undefined)
    }

    pub fn to_number(&self) -> f64 {
        match self {
            JsValue::Undefined => f64::NAN,
            JsValue::Null => 0.0,
            JsValue::Bool(true) => 1.0,
            JsValue::Bool(false) => 0.0,
            JsValue::Number(n) => *n,
            JsValue::String(s) => s.trim().parse::<f64>().unwrap_or(f64::NAN),
            _ => f64::NAN,
        }
    }

    pub fn to_js_string(&self) -> String {
        match self {
            JsValue::Undefined => "undefined".to_string(),
            JsValue::Null => "null".to_string(),
            JsValue::Bool(b) => b.to_string(),
            JsValue::Number(n) => {
                if n.is_nan() {
                    "NaN".to_string()
                } else if n.is_infinite() {
                    if *n > 0.0 {
                        "Infinity".to_string()
                    } else {
                        "-Infinity".to_string()
                    }
                } else if n.fract() == 0.0 && n.abs() < 1e15 {
                    format!("{}", *n as i64)
                } else {
                    n.to_string()
                }
            }
            JsValue::String(s) => s.clone(),
            JsValue::Object(_) => "[object Object]".to_string(),
            JsValue::DomNode(id) => format!("[DomNode({})]", id.0),
            JsValue::NativeFn(_) => "[Function: native]".to_string(),
        }
    }

    pub fn type_of(&self, heap: &GcHeap) -> &'static str {
        match self {
            JsValue::Undefined => "undefined",
            JsValue::Null => "object",
            JsValue::Bool(_) => "boolean",
            JsValue::Number(_) => "number",
            JsValue::String(_) => "string",
            JsValue::NativeFn(_) => "function",
            JsValue::DomNode(_) => "object",
            JsValue::Object(r) => match heap.get(*r) {
                Some(HeapObject::Closure { .. }) => "function",
                _ => "object",
            },
        }
    }
}

impl fmt::Display for JsValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_js_string())
    }
}

/// État d'une `Promise`.
#[derive(Debug, Clone, PartialEq)]
pub enum PromiseState {
    Pending,
    Fulfilled(JsValue),
    Rejected(JsValue),
}

/// Objet stocké sur le tas géré par le Garbage Collector Mark-and-Sweep.
#[derive(Debug, Clone)]
pub enum HeapObject {
    Object(HashMap<String, JsValue>),
    Array(Vec<JsValue>),
    Env {
        vars: HashMap<String, JsValue>,
        parent: Option<GcRef>,
    },
    Closure {
        proto: Rc<FunctionProto>,
        env: GcRef,
        props: HashMap<String, JsValue>,
    },
    Promise {
        state: PromiseState,
        then_callbacks: Vec<JsValue>,
    },
}

struct HeapSlot {
    marked: bool,
    obj: Option<HeapObject>,
}

/// Tas mémoire avec Garbage Collector *Mark-and-Sweep*.
#[derive(Default)]
pub struct GcHeap {
    slots: Vec<HeapSlot>,
    free_list: Vec<usize>,
    live_count: usize,
    next_gc_threshold: usize,
}

impl GcHeap {
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            free_list: Vec::new(),
            live_count: 0,
            next_gc_threshold: 256,
        }
    }

    pub fn alloc(&mut self, obj: HeapObject) -> GcRef {
        self.live_count += 1;
        if let Some(idx) = self.free_list.pop() {
            self.slots[idx] = HeapSlot {
                marked: false,
                obj: Some(obj),
            };
            GcRef(idx)
        } else {
            let idx = self.slots.len();
            self.slots.push(HeapSlot {
                marked: false,
                obj: Some(obj),
            });
            GcRef(idx)
        }
    }

    #[inline]
    pub fn get(&self, r: GcRef) -> Option<&HeapObject> {
        self.slots.get(r.0).and_then(|s| s.obj.as_ref())
    }

    #[inline]
    pub fn get_mut(&mut self, r: GcRef) -> Option<&mut HeapObject> {
        self.slots.get_mut(r.0).and_then(|s| s.obj.as_mut())
    }

    #[inline]
    pub fn live_objects(&self) -> usize {
        self.live_count
    }

    #[inline]
    pub fn should_collect(&self) -> bool {
        self.live_count >= self.next_gc_threshold
    }

    /// Lance un cycle complet Mark-and-Sweep à partir des racines fournies.
    /// Retourne le nombre d'objets libérés.
    pub fn collect_garbage(&mut self, root_values: &[JsValue], root_refs: &[GcRef]) -> usize {
        for slot in &mut self.slots {
            slot.marked = false;
        }

        let mut worklist = Vec::new();
        for v in root_values {
            if let JsValue::Object(r) = v {
                worklist.push(*r);
            }
        }
        worklist.extend_from_slice(root_refs);

        while let Some(r) = worklist.pop() {
            let Some(slot) = self.slots.get_mut(r.0) else {
                continue;
            };
            if slot.marked || slot.obj.is_none() {
                continue;
            }
            slot.marked = true;
            if let Some(obj) = &slot.obj {
                match obj {
                    HeapObject::Object(map) => {
                        for v in map.values() {
                            if let JsValue::Object(child) = v {
                                worklist.push(*child);
                            }
                        }
                    }
                    HeapObject::Array(items) => {
                        for v in items {
                            if let JsValue::Object(child) = v {
                                worklist.push(*child);
                            }
                        }
                    }
                    HeapObject::Env { vars, parent } => {
                        for v in vars.values() {
                            if let JsValue::Object(child) = v {
                                worklist.push(*child);
                            }
                        }
                        if let Some(p) = parent {
                            worklist.push(*p);
                        }
                    }
                    HeapObject::Closure { env, props, .. } => {
                        worklist.push(*env);
                        for v in props.values() {
                            if let JsValue::Object(child) = v {
                                worklist.push(*child);
                            }
                        }
                    }
                    HeapObject::Promise {
                        state,
                        then_callbacks,
                    } => {
                        match state {
                            PromiseState::Fulfilled(v) | PromiseState::Rejected(v) => {
                                if let JsValue::Object(child) = v {
                                    worklist.push(*child);
                                }
                            }
                            PromiseState::Pending => {}
                        }
                        for cb in then_callbacks {
                            if let JsValue::Object(child) = cb {
                                worklist.push(*child);
                            }
                        }
                    }
                }
            }
        }

        let mut freed = 0usize;
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            if slot.obj.is_some() && !slot.marked {
                slot.obj = None;
                self.free_list.push(idx);
                self.live_count -= 1;
                freed += 1;
            }
        }
        self.next_gc_threshold = (self.live_count * 2).max(256);
        freed
    }
}
