pub(super) fn is_rust_keyword(word: &str) -> bool {
    matches!(
        word,
        "as" | "async" | "await" | "break" | "const" | "continue" | "crate" | "dyn" | "else"
            | "enum" | "extern" | "fn" | "for" | "if" | "impl" | "in" | "let" | "loop" | "match"
            | "mod" | "move" | "mut" | "pub" | "ref" | "return" | "static" | "struct" | "super"
            | "trait" | "type" | "unsafe" | "use" | "where" | "while"
    )
}

pub(super) fn is_rust_builtin(word: &str) -> bool {
    matches!(
        word,
        "bool" | "char" | "str" | "u8" | "u16" | "u32" | "u64" | "u128" | "usize" | "i8" | "i16"
            | "i32" | "i64" | "i128" | "isize" | "f32" | "f64" | "self" | "Self" | "true"
            | "false" | "String" | "Vec" | "Option" | "Result" | "Box" | "Arc" | "Rc" | "Some"
            | "None" | "Ok" | "Err"
    )
}

pub(super) fn is_js_ts_keyword(word: &str, is_ts: bool) -> bool {
    let common = matches!(
        word,
        "async" | "await" | "break" | "case" | "catch" | "class" | "const" | "continue"
            | "default" | "delete" | "do" | "else" | "export" | "extends" | "finally" | "for"
            | "from" | "function" | "if" | "import" | "in" | "instanceof" | "let" | "new" | "of"
            | "return" | "static" | "super" | "switch" | "this" | "throw" | "try" | "typeof"
            | "var" | "void" | "while" | "with" | "yield"
    );
    common
        || (is_ts
            && matches!(
                word,
                "abstract" | "as" | "declare" | "enum" | "implements" | "infer" | "interface"
                    | "is" | "keyof" | "namespace" | "private" | "protected" | "public"
                    | "readonly" | "satisfies" | "type"
            ))
}

pub(super) fn is_js_ts_builtin(word: &str, is_ts: bool) -> bool {
    let common = matches!(
        word,
        "true" | "false" | "null" | "undefined" | "NaN" | "Infinity" | "console" | "Math"
            | "Promise" | "Object" | "Array" | "Map" | "Set" | "Error" | "JSON"
    );
    common
        || (is_ts
            && matches!(
                word,
                "string" | "number" | "boolean" | "any" | "unknown" | "never" | "Record"
                    | "Partial" | "Required"
            ))
}

pub(super) fn is_python_keyword(word: &str) -> bool {
    matches!(
        word,
        "and" | "as" | "assert" | "async" | "await" | "break" | "case" | "class" | "continue"
            | "def" | "del" | "elif" | "else" | "except" | "finally" | "for" | "from" | "global"
            | "if" | "import" | "in" | "is" | "lambda" | "match" | "nonlocal" | "not" | "or"
            | "pass" | "raise" | "return" | "try" | "while" | "with" | "yield"
    )
}

pub(super) fn is_python_builtin(word: &str) -> bool {
    matches!(
        word,
        "True" | "False" | "None" | "self" | "cls" | "str" | "int" | "float" | "bool" | "dict"
            | "list" | "set" | "tuple" | "bytes" | "len" | "range" | "print" | "enumerate" | "zip"
            | "map" | "filter" | "isinstance" | "getattr" | "setattr" | "hasattr" | "open"
            | "repr" | "abs" | "min" | "max" | "sum" | "sorted" | "reversed" | "any" | "all"
            | "super"
    )
}

pub(super) fn is_go_keyword(word: &str) -> bool {
    matches!(
        word,
        "break" | "case" | "chan" | "const" | "continue" | "default" | "defer" | "else"
            | "fallthrough" | "for" | "func" | "go" | "goto" | "if" | "import" | "interface"
            | "map" | "package" | "range" | "return" | "select" | "struct" | "switch" | "type"
            | "var"
    )
}

pub(super) fn is_go_builtin(word: &str) -> bool {
    matches!(
        word,
        "true" | "false" | "nil" | "iota" | "make" | "new" | "len" | "cap" | "append" | "copy"
            | "delete" | "close" | "panic" | "recover" | "print" | "println" | "error" | "string"
            | "bool" | "byte" | "rune" | "any" | "int" | "int8" | "int16" | "int32" | "int64"
            | "uint" | "uint8" | "uint16" | "uint32" | "uint64" | "uintptr" | "float32"
            | "float64"
    )
}

pub(super) fn is_c_cpp_keyword(word: &str) -> bool {
    matches!(
        word,
        "auto" | "bool" | "break" | "case" | "catch" | "char" | "class" | "co_await"
            | "co_return" | "co_yield" | "concept" | "const" | "consteval" | "constexpr"
            | "continue" | "default" | "delete" | "do" | "double" | "else" | "enum" | "explicit"
            | "extern" | "final" | "float" | "for" | "friend" | "goto" | "if" | "inline" | "int"
            | "long" | "mutable" | "namespace" | "new" | "noexcept" | "nullptr" | "operator"
            | "override" | "private" | "protected" | "public" | "register" | "requires"
            | "return" | "short" | "signed" | "sizeof" | "static" | "struct" | "switch"
            | "template" | "this" | "throw" | "try" | "typedef" | "typename" | "union"
            | "unsigned" | "using" | "virtual" | "void" | "volatile" | "while"
    )
}

pub(super) fn is_c_cpp_builtin(word: &str) -> bool {
    matches!(
        word,
        "true" | "false" | "NULL" | "size_t" | "ssize_t" | "uint8_t" | "uint16_t" | "uint32_t"
            | "uint64_t" | "int8_t" | "int16_t" | "int32_t" | "int64_t" | "std" | "string"
            | "vector" | "unique_ptr" | "shared_ptr"
    )
}

pub(super) fn is_sql_keyword_ci(word: &str) -> bool {
    let upper = word.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "SELECT" | "FROM" | "WHERE" | "JOIN" | "LEFT" | "RIGHT" | "INNER" | "OUTER" | "FULL"
            | "CROSS" | "ON" | "INSERT" | "INTO" | "VALUES" | "UPDATE" | "SET" | "DELETE"
            | "CREATE" | "ALTER" | "DROP" | "TABLE" | "INDEX" | "VIEW" | "PRIMARY" | "FOREIGN"
            | "KEY" | "REFERENCES" | "GROUP" | "BY" | "ORDER" | "ASC" | "DESC" | "HAVING"
            | "LIMIT" | "OFFSET" | "AS" | "AND" | "OR" | "NOT" | "NULL" | "IS" | "IN"
            | "EXISTS" | "DISTINCT" | "UNION" | "ALL" | "CASE" | "WHEN" | "THEN" | "ELSE"
            | "END" | "DEFAULT" | "UNIQUE" | "CONSTRAINT" | "BEGIN" | "COMMIT" | "ROLLBACK"
            | "TRUE" | "FALSE" | "COUNT" | "SUM" | "AVG" | "MIN" | "MAX"
    )
}
