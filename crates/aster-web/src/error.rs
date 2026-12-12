//! The errors of the contract (`protocol.md`, section 3).

use serde_json::{Value, json};

/// The reasons an `invalid_op` can give. The first ones are the contract's;
/// `structure_blocked`, `sheet_held` and `bad_formula` are this server's
/// additions: a sheet that holds something (an Excel table, a chart over
/// cells) that cannot follow inserted or deleted lines, or that deleting
/// the sheet would leave broken, and a formula the engine cannot read.
pub mod reason {
    pub const BAD_SHEET_NAME: &str = "bad_sheet_name";
    pub const NAME_TAKEN: &str = "name_taken";
    pub const LAST_SHEET: &str = "last_sheet";
    pub const OUT_OF_RANGE: &str = "out_of_range";
    pub const TOO_MANY_CELLS: &str = "too_many_cells";
    pub const FORMULA_REACHES_OUTSIDE: &str = "formula_reaches_outside";
    pub const NOTHING_TO_UNDO: &str = "nothing_to_undo";
    pub const NOTHING_TO_REDO: &str = "nothing_to_redo";
    pub const BAD_STYLE: &str = "bad_style";
    pub const BAD_NAME: &str = "bad_name";
    pub const STRUCTURE_BLOCKED: &str = "structure_blocked";
    pub const SHEET_HELD: &str = "sheet_held";
    pub const BAD_FORMULA: &str = "bad_formula";
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    ParseError,
    InvalidRequest,
    MethodNotFound,
    InvalidParams,
    Internal,
    NotFound,
    NotJoined,
    Forbidden,
    Conflict,
    InvalidOp,
    TooLarge,
    Unauthorized,
    BadFile,
}

impl Kind {
    pub fn code(self) -> i64 {
        match self {
            Kind::ParseError => -32700,
            Kind::InvalidRequest => -32600,
            Kind::MethodNotFound => -32601,
            Kind::InvalidParams => -32602,
            Kind::Internal => -32603,
            Kind::NotFound => -32001,
            Kind::NotJoined => -32002,
            Kind::Forbidden => -32003,
            Kind::Conflict => -32004,
            Kind::InvalidOp => -32005,
            Kind::TooLarge => -32006,
            Kind::Unauthorized => -32007,
            Kind::BadFile => -32008,
        }
    }

    /// The `data.code` word of an application error; the standard
    /// JSON-RPC errors have none.
    fn word(self) -> Option<&'static str> {
        Some(match self {
            Kind::NotFound => "not_found",
            Kind::NotJoined => "not_joined",
            Kind::Forbidden => "forbidden",
            Kind::Conflict => "conflict",
            Kind::InvalidOp => "invalid_op",
            Kind::TooLarge => "too_large",
            Kind::Unauthorized => "unauthorized",
            Kind::BadFile => "bad_file",
            _ => return None,
        })
    }
}

/// An error answer: what went wrong, in English for the logs, and for an
/// `invalid_op` the reason the client chooses its text by.
#[derive(Clone, Debug, PartialEq)]
pub struct ApiError {
    pub kind: Kind,
    pub message: String,
    pub reason: Option<&'static str>,
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(kind: Kind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            reason: None,
        }
    }

    pub fn invalid_op(reason: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind: Kind::InvalidOp,
            message: message.into(),
            reason: Some(reason),
        }
    }

    pub fn params(message: impl Into<String>) -> Self {
        Self::new(Kind::InvalidParams, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(Kind::NotFound, message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(Kind::Forbidden, message)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new(Kind::Conflict, message)
    }

    /// Something went wrong on our side. The cause goes to the log, the
    /// caller only learns that it was ours.
    pub fn internal(cause: impl std::fmt::Display) -> Self {
        eprintln!("aster-web: internal error: {cause}");
        Self::new(Kind::Internal, "internal error")
    }

    /// The JSON-RPC `error` object.
    pub fn to_json(&self) -> Value {
        let mut error = json!({ "code": self.kind.code(), "message": self.message });
        if let Some(word) = self.kind.word() {
            let mut data = json!({ "code": word });
            if let Some(reason) = self.reason {
                data["reason"] = json!(reason);
            }
            error["data"] = data;
        }
        error
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_error_examples_of_the_contract_are_what_we_write() {
        let text = include_str!("../api/examples.json");
        let all: Value = serde_json::from_str(text).unwrap();
        let errors = all["errors"].as_array().unwrap();
        let ours = [
            (Kind::NotFound, None),
            (Kind::NotJoined, None),
            (Kind::Forbidden, None),
            (Kind::Conflict, None),
            (Kind::InvalidOp, Some(reason::NAME_TAKEN)),
            (Kind::TooLarge, None),
            (Kind::Unauthorized, None),
            (Kind::BadFile, None),
        ];
        assert_eq!(errors.len(), ours.len());
        for (example, (kind, why)) in errors.iter().zip(ours) {
            let error = ApiError {
                kind,
                message: example["message"].as_str().unwrap().to_owned(),
                reason: why,
            };
            assert_eq!(&error.to_json(), example);
        }
    }

    #[test]
    fn standard_errors_have_no_data() {
        let error = ApiError::new(Kind::MethodNotFound, "no such method");
        assert_eq!(error.to_json()["code"], -32601);
        assert!(error.to_json().get("data").is_none());
    }
}
