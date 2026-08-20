# Gramática Formal de Link.ai (v0.2 EBNF)

Esta especificación describe la gramática formal y léxica del lenguaje **Link.ai** (`.link`).

---

## 1. Léxico y Tokens

```ebnf
Letter          = "a" ... "z" | "A" ... "Z" | "_" ;
Digit           = "0" ... "9" ;
Ident           = Letter { Letter | Digit } ;
IntLit          = Digit { Digit } ;
FloatLit        = Digit { Digit } "." Digit { Digit } ;
StringLit       = '"' { AnyCharExceptQuote | EscapeSeq } '"' ;
EscapeSeq       = '\n' | '\t' | '\"' | '\\' | '\u' HexDigit HexDigit HexDigit HexDigit ;

Keyword         = "type" | "enum" | "service" | "rpc" | "stream" | "match"
                | "import" | "from" | "pub" | "const" | "fn" | "let" | "mut"
                | "return" | "if" | "else" | "while" | "parallel" | "test" | "true" | "false"
                | "null" | "component" | "state" | "view" | "onMount" | "for"
                | "in" | "await" | "async" | "capability" | "with" | "agent" ;

Punctuation     = "{" | "}" | "(" | ")" | "[" | "]" | "," | ";" | ":" | "?" | "??"
                | "@" | "|" | "<" | ">" | "=" | "->" | "=>" | "." | "</" | "/>"
                | "+" | "-" | "*" | "/" | "%" | "==" | "!=" | "<=" | ">="
                | "&&" | "||" | "!" ;
```

---

## 2. Estructura de Programa e Ítems

```ebnf
Program         = { Item } ;

Item            = TypeDecl
                | EnumDecl
                | ConstDecl
                | FnDecl
                | ServiceDecl
                | DbDecl
                | CapabilityDecl
                | ComponentDecl
                | AgentDecl
                | TestBlock
                | ImportDecl ;
```

### 2.1 Declaraciones de Tipos y Enums
```ebnf
TypeDecl        = "type" Ident "=" TypeExpr [ ";" ] ;

EnumDecl        = "enum" Ident "{" [ VariantList ] "}" ;
VariantList     = Variant { "," Variant } [ "," ] ;
Variant         = Ident [ "{" [ FieldList ] "}" ] ;

FieldList       = Field { "," Field } [ "," ] ;
Field           = Ident [ "?" ] ":" TypeExpr ;

TypeExpr        = SimpleType { "|" SimpleType } ;
SimpleType      = Ident [ "<" TypeExprList ">" ]
                | StructType
                | TupleType
                | FunctionType
                | SimpleType "[]"
                | SimpleType "?" ;

StructType      = "{" [ FieldList ] "}" ;
TupleType       = "(" TypeExpr "," { TypeExpr } ")" ;
FunctionType    = "(" [ TypeExprList ] ")" "->" TypeExpr ;
TypeExprList    = TypeExpr { "," TypeExpr } ;
```

### 2.2 Sistema de Capacidades y Efectos
```ebnf
CapabilityDecl  = "capability" Ident "{" [ IdentList ] "}" ;
IdentList       = Ident { "," Ident } [ "," ] ;
```

### 2.3 Servicios Backend y Base de Datos
```ebnf
ServiceDecl     = "service" Ident [ "with" IdentList ] "{" { ServiceMember } "}" ;
ServiceMember   = [ Decorator ] ( RpcDecl | StreamDecl ) ;
Decorator       = "@" Ident [ "(" Expr ")" ] ;

RpcDecl         = "rpc" Ident "(" [ ParamList ] ")" [ "->" TypeExpr ] Block ;
StreamDecl      = "stream" Ident "(" [ ParamList ] ")" [ "->" TypeExpr ] Block ;

ParamList       = Param { "," Param } [ "," ] ;
Param           = Ident ":" TypeExpr [ "=" Expr ] ;

DbDecl          = "db" "{" { DbCollection } "}" ;
DbCollection    = Ident ":" Ident "[]" [ "," ] ;
```

### 2.4 Bloques Nativos de Agentes de IA (MCP)
```ebnf
AgentDecl       = "agent" Ident "{" { AgentProp } "}" ;
AgentProp       = "description" ":" StringLit
                | "input" ":" "{" [ FieldList ] "}"
                | "output" ":" TypeExpr
                | "execute" Block ;
```

### 2.5 Componentes Reactivos Frontend (UI)
```ebnf
ComponentDecl   = "component" Ident [ "(" [ ParamList ] ")" ] [ "with" IdentList ] "{" { ComponentMember } "}" ;
ComponentMember = StateDecl
                | OnMountBlock
                | ViewBlock ;

StateDecl       = "state" Ident [ "?" ] [ ":" TypeExpr ] [ "=" Expr ] [ ";" ] ;
OnMountBlock    = "onMount" Block ;
ViewBlock       = "view" "{" ViewNode "}" ;

ViewNode        = JsxElement
                | ViewText
                | ViewIf
                | ViewFor
                | ViewExpr ;

JsxElement      = "<" Ident { JsxAttr } ( "/>" | ">" { ViewNode } "</" Ident ">" ) ;
JsxAttr         = Ident [ "=" ( StringLit | "{" Expr "}" ) ] ;

ViewIf          = "if" Expr "{" ViewNode "}" [ "else" "{" ViewNode "}" ] ;
ViewFor         = "for" Ident "in" Expr "{" ViewNode "}" ;
ViewExpr        = "{" Expr "}" ;
ViewText        = StringLit ;
```

---

## 3. Sentencias y Expresiones

```ebnf
Block           = "{" { Stmt } "}" ;

Stmt            = LetStmt
                | AssignStmt
                | ReturnStmt
                | WhileStmt
                | ParallelStmt
                | ExprStmt ;

LetStmt         = "let" [ "mut" ] Ident [ ":" TypeExpr ] "=" Expr ";" ;
AssignStmt      = Expr "=" Expr ";" ;
ReturnStmt      = "return" [ Expr ] ";" ;
WhileStmt       = "while" Expr Block ;
ExprStmt        = Expr ";" ;

/// Bloque B v0 (SPEC.md §6.2): cada `Expr` tiene que ser sintácticamente
/// `http.get(...)`/`http.post(...)` (verificado por el checker, no por
/// esta gramática) -- corre en su propio hilo de SO, todos se unen antes
/// de seguir.
ParallelStmt    = "parallel" "{" { Ident "=" Expr ";" } "}" ;

Expr            = NullCoalescingExpr ;
NullCoalescingExpr = LogicalOrExpr { "??" LogicalOrExpr } ;
LogicalOrExpr   = LogicalAndExpr { "||" LogicalAndExpr } ;
LogicalAndExpr  = EqualityExpr { "&&" EqualityExpr } ;
EqualityExpr    = RelationalExpr { ( "==" | "!=" ) RelationalExpr } ;
RelationalExpr  = AdditiveExpr { ( "<" | "<=" | ">" | ">=" ) AdditiveExpr } ;
AdditiveExpr    = MultiplicativeExpr { ( "+" | "-" ) MultiplicativeExpr } ;
MultiplicativeExpr = UnaryExpr { ( "*" | "/" | "%" ) UnaryExpr } ;
UnaryExpr       = ( "!" | "-" | "await" ) UnaryExpr | PostfixExpr ;

PostfixExpr     = PrimaryExpr { CallSuffix | FieldSuffix | IndexSuffix | OptionalFieldSuffix } ;
CallSuffix      = "(" [ ExprList ] ")" ;
FieldSuffix     = "." Ident ;
OptionalFieldSuffix = "?." Ident ;
IndexSuffix     = "[" Expr "]" ;

PrimaryExpr     = Literal
                | Ident
                | StructLit
                | ParenOrTupleExpr
                | ClosureExpr
                | MatchExpr
                | IfExpr ;

ClosureExpr     = "|" [ ClosureParamList ] "|" Block ;
ClosureParamList = Ident [ ":" TypeExpr ] { "," Ident [ ":" TypeExpr ] } ;

MatchExpr       = "match" Expr "{" { MatchArm } "}" ;
MatchArm        = Pattern "=>" ( Expr | Block ) [ "," ] ;
Pattern         = Ident [ "." Ident ] [ "{" [ PatternFieldList ] "}" ] ;

IfExpr          = "if" Expr Block "else" ( Block | IfExpr ) ;
```
