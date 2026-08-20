/// Posición de un token/error en el código fuente.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub col: usize,
}

impl Span {
    pub fn new(start: usize, end: usize, line: usize, col: usize) -> Self {
        Span { start, end, line, col }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Literales
    Int(i64),
    Float(f64),
    Str(String),
    Ident(String),

    // Palabras clave Backend & Base
    Type,
    Enum,
    Service,
    Rpc,
    Stream,
    Match,
    Import,
    From,
    Pub,
    Const,
    Fn,
    Let,
    Mut,
    Return,
    If,
    Else,
    While,
    /// Bloque B v0 (concurrencia estructurada, acotada): `parallel { a =
    /// http.get(...); b = http.get(...); }` corre cada binding en su
    /// propio hilo de SO y se une antes de seguir. Ver la nota de módulo
    /// en `runtime/parallel.rs` para por qué está limitado a
    /// `http.get`/`http.post` en v0 -- no `infer(...)` ni ninguna otra
    /// expresión, `db`, ni variables del entorno externo.
    Parallel,
    Test,
    True,
    False,
    Null,

    // Palabras clave Fullstack & UI (Link.ai v0.2)
    Component,
    State,
    View,
    OnMount,
    For,
    In,
    Await,
    Async,

    // Palabras clave Sistema de Capacidades / Efectos
    Capability,
    With,

    // Palabras clave AI-Native / Agentes
    Agent,

    // Puntuación
    LBrace,   // {
    RBrace,   // }
    LParen,   // (
    RParen,   // )
    LBracket, // [
    RBracket, // ]
    Comma,    // ,
    Semi,     // ;
    Colon,    // :
    Question, // ?
    QuestionQuestion, // ?? (null coalescing)
    At,       // @
    Pipe,     // |
    Lt,       // <
    Gt,       // >
    Equals,   // =
    Arrow,    // ->
    FatArrow, // =>
    Dot,      // .

    // Puntuación UI / JSX
    LtSlash,  // </
    SlashGt,  // />

    // Operadores
    Plus,     // +
    Minus,    // -
    Star,     // *
    Slash,    // /
    Percent,  // %
    EqEq,     // ==
    NotEq,    // !=
    LtEq,     // <=
    GtEq,     // >=
    AmpAmp,   // &&
    PipePipe, // ||
    Bang,     // !

    Eof,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

impl Token {
    pub fn new(kind: TokenKind, span: Span) -> Self {
        Token { kind, span }
    }
}

/// Reconoce las palabras clave de Link.ai (backend, frontend isomórfico, capacidades y agentes).
pub fn keyword_from_str(s: &str) -> Option<TokenKind> {
    Some(match s {
        "type" => TokenKind::Type,
        "enum" => TokenKind::Enum,
        "service" => TokenKind::Service,
        "rpc" => TokenKind::Rpc,
        "stream" => TokenKind::Stream,
        "match" => TokenKind::Match,
        "import" => TokenKind::Import,
        "from" => TokenKind::From,
        "pub" => TokenKind::Pub,
        "const" => TokenKind::Const,
        "fn" => TokenKind::Fn,
        "let" => TokenKind::Let,
        "mut" => TokenKind::Mut,
        "return" => TokenKind::Return,
        "if" => TokenKind::If,
        "else" => TokenKind::Else,
        "while" => TokenKind::While,
        "parallel" => TokenKind::Parallel,
        "test" => TokenKind::Test,
        "true" => TokenKind::True,
        "false" => TokenKind::False,
        "null" => TokenKind::Null,

        // UI & Isomorphic Frontend
        "component" => TokenKind::Component,
        "state" => TokenKind::State,
        "view" => TokenKind::View,
        "onMount" => TokenKind::OnMount,
        "for" => TokenKind::For,
        "in" => TokenKind::In,
        "await" => TokenKind::Await,
        "async" => TokenKind::Async,

        // Capabilities
        "capability" => TokenKind::Capability,
        "with" => TokenKind::With,

        // AI Agents
        "agent" => TokenKind::Agent,

        _ => return None,
    })
}
