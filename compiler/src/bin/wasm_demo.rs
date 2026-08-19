use linkc::checker::Checker;
use linkc::lexer::tokenize;
use linkc::parser::parse;
use linkc::runtime::db::Db;
use linkc::runtime::invoke_rpc;
use serde_json::json;
use std::path::Path;

const SOURCE: &str = r#"
type User = {
    id: Int,
    name: String,
    email: String?,
    createdAt: Timestamp,
}

db {
    users: User[],
}

service UserService with Db {
    rpc list() -> User[] {
        db.users.all()
    }

    rpc get(id: Int) -> User? {
        db.users.find(id)
    }

    rpc create(name: String, email: String?) -> User {
        db.users.insert(User {
            id: 0,
            name: name,
            email: email,
            createdAt: now(),
        })
    }
}
"#;

fn main() {
    let tokens = tokenize(SOURCE).unwrap_or_else(|e| panic!("{e}"));
    let program = parse(tokens).unwrap_or_else(|errors| {
        for e in &errors {
            eprintln!("{e}");
        }
        std::process::exit(1);
    });
    if let Err(errors) = Checker::check_program(&program) {
        for e in &errors {
            eprintln!("{e}");
        }
        std::process::exit(1);
    }

    let db = Db::new(&program, Path::new(":memory:"));

    let created = invoke_rpc(
        &program,
        "UserService",
        "create",
        &json!({
            "name": "Ada Lovelace",
            "email": "ada@example.com"
        }),
        &db,
    )
    .unwrap_or_else(|e| panic!("{e}"));
    println!("created: {created:?}");

    let list = invoke_rpc(&program, "UserService", "list", &json!({}), &db).unwrap_or_else(|e| panic!("{e}"));
    println!("list: {list:?}");
}
