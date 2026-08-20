// Árbol de sintaxis abstracta para Link.ai (AgentLang v0.2)
// Soporta Tipos, Servicios Backend, Capacidades, Componentes UI y Bloques de Agentes.

use crate::token::Span;

/// Envoltorio genérico que asocia un `Span` a un nodo del AST.
#[derive(Debug, Clone)]
pub struct Spanned<T> {
    pub node: T,
    pub span: Span,
}

impl<T: PartialEq> PartialEq for Spanned<T> {
    fn eq(&self, other: &Self) -> bool {
        self.node == other.node
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Item {
    Import(ImportDecl),
    Type(TypeDecl),
    Enum(EnumDecl),
    Capability(CapabilityDecl),
    Service(ServiceDecl),
    Component(ComponentDecl),
    Agent(AgentDecl),
    Const(ConstDecl),
    Fn(FnDecl),
    Db(DbDecl),
    Test(TestDecl),
}

/// Declaración de Capacidad / Efecto `capability Db { query, insert }`
#[derive(Debug, Clone)]
pub struct CapabilityDecl {
    pub name: String,
    pub methods: Vec<String>,
    pub span: Span,
}

impl PartialEq for CapabilityDecl {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.methods == other.methods
    }
}

/// Declaración de Componente Frontend `component UserCard(...) with Dom { ... }`
#[derive(Debug, Clone)]
pub struct ComponentDecl {
    pub name: String,
    pub params: Vec<Param>,
    pub capabilities: Vec<String>,
    pub state: Vec<StateDecl>,
    pub on_mount: Option<Block>,
    pub view: ViewBlock,
    pub span: Span,
}

impl PartialEq for ComponentDecl {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.params == other.params
            && self.capabilities == other.capabilities
            && self.state == other.state
            && self.on_mount == other.on_mount
            && self.view == other.view
    }
}

/// Estado reactivo interno de un componente `state users: User[] = []`
#[derive(Debug, Clone)]
pub struct StateDecl {
    pub name: String,
    pub optional: bool,
    pub ty: Option<TypeExpr>,
    pub init: Option<Spanned<Expr>>,
    pub span: Span,
}

impl PartialEq for StateDecl {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.optional == other.optional
            && self.ty == other.ty
            && self.init == other.init
    }
}

/// Bloque de vista UI `view { <div ...>...</div> }`
#[derive(Debug, Clone, PartialEq)]
pub struct ViewBlock {
    pub root: ViewNode,
    pub span: Span,
}

/// Nodo de Vista (JSX / Template UI)
#[derive(Debug, Clone, PartialEq)]
pub enum ViewNode {
    Element(JsxElement),
    Text(String),
    Expr(Spanned<Expr>),
    If {
        cond: Spanned<Expr>,
        then_branch: Box<ViewNode>,
        else_branch: Option<Box<ViewNode>>,
    },
    For {
        item: String,
        iter: Spanned<Expr>,
        body: Box<ViewNode>,
    },
    Fragment(Vec<ViewNode>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct JsxElement {
    pub tag: String,
    pub attributes: Vec<JsxAttr>,
    pub children: Vec<ViewNode>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct JsxAttr {
    pub name: String,
    pub value: JsxAttrValue,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum JsxAttrValue {
    StringLit(String),
    Expr(Spanned<Expr>),
}

/// Declaración de Herramienta de Agente de IA `agent SearchUsers { ... }`
#[derive(Debug, Clone)]
pub struct AgentDecl {
    pub name: String,
    pub description: String,
    pub input_fields: Vec<Field>,
    pub output_ty: TypeExpr,
    pub body: Block,
    pub span: Span,
}

impl PartialEq for AgentDecl {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.description == other.description
            && self.input_fields == other.input_fields
            && self.output_ty == other.output_ty
            && self.body == other.body
    }
}

/// Bloque de test integrado `test "nombre" { ... }`
#[derive(Debug, Clone, PartialEq)]
pub struct TestDecl {
    pub name: String,
    pub name_span: Option<Span>,
    pub body: Block,
    pub span: Span,
}

/// `db { users: User[], posts: Post[] }`
#[derive(Debug, Clone)]
pub struct DbDecl {
    pub collections: Vec<Field>,
    pub span: Span,
}

impl PartialEq for DbDecl {
    fn eq(&self, other: &Self) -> bool {
        self.collections == other.collections
    }
}

#[derive(Debug, Clone)]
pub struct ImportDecl {
    pub names: Vec<String>,
    pub from: String,
    pub span: Span,
}

impl PartialEq for ImportDecl {
    fn eq(&self, other: &Self) -> bool {
        self.names == other.names && self.from == other.from
    }
}

#[derive(Debug, Clone)]
pub struct TypeDecl {
    pub name: String,
    pub type_params: Vec<String>,
    pub ty: TypeExpr,
    pub span: Span,
}

impl PartialEq for TypeDecl {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.type_params == other.type_params && self.ty == other.ty
    }
}

#[derive(Debug, Clone)]
pub struct EnumDecl {
    pub name: String,
    pub type_params: Vec<String>,
    pub variants: Vec<Variant>,
    pub span: Span,
}

impl PartialEq for EnumDecl {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.type_params == other.type_params && self.variants == other.variants
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Variant {
    pub name: String,
    pub fields: Option<Vec<Field>>,
}

#[derive(Debug, Clone)]
pub struct Field {
    pub name: String,
    pub optional: bool,
    pub ty: TypeExpr,
    pub name_span: Span,
}

impl PartialEq for Field {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.optional == other.optional && self.ty == other.ty
    }
}

#[derive(Debug, Clone)]
pub struct ConstDecl {
    pub name: String,
    pub ty: TypeExpr,
    pub value: Spanned<Expr>,
    pub span: Span,
}

impl PartialEq for ConstDecl {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.ty == other.ty && self.value == other.value
    }
}

#[derive(Debug, Clone)]
pub struct ServiceDecl {
    pub name: String,
    pub capabilities: Vec<String>,
    pub members: Vec<Member>,
    pub span: Span,
}

impl PartialEq for ServiceDecl {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.capabilities == other.capabilities && self.members == other.members
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Member {
    Rpc(RpcDecl),
    Stream(RpcDecl),
}

#[derive(Debug, Clone)]
pub struct RpcDecl {
    pub name: String,
    pub params: Vec<Param>,
    pub return_type: TypeExpr,
    pub body: Block,
    pub annotation: Option<Annotation>,
    pub span: Span,
}

impl PartialEq for RpcDecl {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.params == other.params
            && self.return_type == other.return_type
            && self.body == other.body
            && self.annotation == other.annotation
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Annotation {
    Authenticated,
    Requires { enum_name: String, variant_name: String },
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub ty: TypeExpr,
    pub default: Option<Spanned<Expr>>,
    pub name_span: Span,
}

impl PartialEq for Param {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name && self.ty == other.ty && self.default == other.default
    }
}

#[derive(Debug, Clone)]
pub struct FnDecl {
    pub name: String,
    pub params: Vec<Param>,
    pub return_type: TypeExpr,
    pub body: Block,
    pub span: Span,
}

impl PartialEq for FnDecl {
    fn eq(&self, other: &Self) -> bool {
        self.name == other.name
            && self.params == other.params
            && self.return_type == other.return_type
            && self.body == other.body
    }
}

#[derive(Debug, Clone)]
pub enum TypeExpr {
    Named(String, Vec<TypeExpr>, Span),
    Struct(Vec<Field>),
    Map(Box<TypeExpr>, Box<TypeExpr>),
    Tuple(Vec<TypeExpr>),
    Function(Vec<TypeExpr>, Box<TypeExpr>),
    Optional(Box<TypeExpr>),
    List(Box<TypeExpr>),
    Union(Vec<TypeExpr>),
}

impl PartialEq for TypeExpr {
    fn eq(&self, other: &Self) -> bool {
        use TypeExpr::*;
        match (self, other) {
            (Named(n1, a1, _), Named(n2, a2, _)) => n1 == n2 && a1 == a2,
            (Struct(f1), Struct(f2)) => f1 == f2,
            (Map(k1, v1), Map(k2, v2)) => k1 == k2 && v1 == v2,
            (Tuple(t1), Tuple(t2)) => t1 == t2,
            (Function(p1, r1), Function(p2, r2)) => p1 == p2 && r1 == r2,
            (Optional(a), Optional(b)) => a == b,
            (List(a), List(b)) => a == b,
            (Union(a), Union(b)) => a == b,
            _ => false,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Block {
    pub stmts: Vec<Spanned<Stmt>>,
    pub tail: Option<Box<Spanned<Expr>>>,
    pub span: Span,
}

impl PartialEq for Block {
    fn eq(&self, other: &Self) -> bool {
        self.stmts == other.stmts && self.tail == other.tail
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    Let {
        name: String,
        mutable: bool,
        ty: Option<TypeExpr>,
        value: Spanned<Expr>,
    },
    Return(Option<Spanned<Expr>>),
    Expr(Spanned<Expr>),
    Assign {
        name: String,
        value: Spanned<Expr>,
    },
    While {
        cond: Spanned<Expr>,
        body: Block,
    },
    /// `parallel { a = http.get(url1); b = http.get(url2); }` (Bloque B v0)
    /// -- cada binding corre en su propio hilo de SO, todos se unen antes
    /// de seguir. Cada `value` tiene que ser SINTÁCTICAMENTE una llamada a
    /// `http.get`/`http.post` (verificado en checker.rs) -- es lo que hace
    /// posible lanzar hilos reales sin tocar `Env`/`Checker` (ninguno de
    /// los dos es `Send`, ver runtime/parallel.rs). Después del bloque,
    /// cada `name` queda ligado en el scope que sigue, como un `let`.
    Parallel {
        bindings: Vec<(String, Spanned<Expr>)>,
        span: Span,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Int(i64),
    Float(f64),
    Str(String),
    Bool(bool),
    Null,
    Ident(String),
    FieldAccess {
        base: Box<Spanned<Expr>>,
        field: String,
    },
    Call {
        callee: Box<Spanned<Expr>>,
        args: Vec<Spanned<Expr>>,
    },
    ArrayLit(Vec<Spanned<Expr>>),
    Index {
        base: Box<Spanned<Expr>>,
        index: Box<Spanned<Expr>>,
    },
    TupleLit(Vec<Spanned<Expr>>),
    TupleIndex {
        base: Box<Spanned<Expr>>,
        index: usize,
    },
    StructLit {
        name: String,
        variant: Option<String>,
        fields: Vec<(String, Spanned<Expr>)>,
    },
    Match {
        scrutinee: Box<Spanned<Expr>>,
        arms: Vec<MatchArm>,
    },
    If {
        cond: Box<Spanned<Expr>>,
        then_block: Block,
        else_block: Block,
    },
    Binary {
        op: BinaryOp,
        left: Box<Spanned<Expr>>,
        right: Box<Spanned<Expr>>,
    },
    Unary {
        op: UnaryOp,
        operand: Box<Spanned<Expr>>,
    },
    Await(Box<Spanned<Expr>>),
    Paren(Box<Spanned<Expr>>),
    Closure {
        params: Vec<ClosureParam>,
        body: Block,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClosureParam {
    pub name: String,
    pub ty: Option<TypeExpr>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    And,
    Or,
    NullCoalesce,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Debug, Clone)]
pub struct MatchArm {
    pub pattern: Pattern,
    pub guard: Option<Spanned<Expr>>,
    pub body: MatchArmBody,
    pub span: Span,
}

impl PartialEq for MatchArm {
    fn eq(&self, other: &Self) -> bool {
        self.pattern == other.pattern && self.guard == other.guard && self.body == other.body
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum MatchArmBody {
    Expr(Spanned<Expr>),
    Block(Block),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pattern {
    Bind(String),
    Literal(LiteralPattern),
    Variant {
        enum_name: String,
        variant_name: String,
        fields: Option<Vec<FieldPattern>>,
    },
    Or(Vec<Pattern>),
    Type(String, TypeExpr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum LiteralPattern {
    Int(i64),
    Str(String),
    Bool(bool),
}

#[derive(Debug, Clone, PartialEq)]
pub struct FieldPattern {
    pub name: String,
    pub pattern: Pattern,
}

/// Reconoce el shape de un `stream`: `while true { db.<coleccion>.subscribe() }`
pub fn recognize_live_subscribe(body: &Block) -> Option<&str> {
    let [stmt] = body.stmts.as_slice() else { return None };
    if body.tail.is_some() {
        return None;
    }
    let Stmt::While { cond, body: loop_body } = &stmt.node else { return None };
    if !matches!(cond.node, Expr::Bool(true)) {
        return None;
    }
    if !loop_body.stmts.is_empty() {
        return None;
    }
    let Expr::Call { callee, args } = &loop_body.tail.as_ref()?.node else { return None };
    if !args.is_empty() {
        return None;
    }
    let Expr::FieldAccess { base, field } = &callee.node else { return None };
    if field != "subscribe" {
        return None;
    }
    let Expr::FieldAccess { base: db_ident, field: collection } = &base.node else { return None };
    matches!(&db_ident.node, Expr::Ident(n) if n == "db").then(|| collection.as_str())
}
