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
    pub const BAD_USERNAME: &str = "bad_username";
    pub const USERNAME_TAKEN: &str = "username_taken";
    pub const BAD_PASSWORD: &str = "bad_password";
    pub const OWN_ACCOUNT: &str = "own_account";
    pub const IS_OWNER: &str = "is_owner";
    pub const WRONG_KIND: &str = "wrong_kind";
    pub const BAD_EDITS: &str = "bad_edits";
    pub const BAD_TEXT: &str = "bad_text";
    pub const BAD_ID: &str = "bad_id";
    pub const ID_TAKEN: &str = "id_taken";
    pub const WRONG_BLOCK: &str = "wrong_block";
    pub const BAD_LINK: &str = "bad_link";
    pub const LAST_CELL: &str = "last_cell";
    pub const WRONG_SHAPE: &str = "wrong_shape";
}

/// The reasons a `forbidden` gives.
pub mod forbidden {
    pub const READ_ONLY: &str = "read_only";
    pub const OWNER_ONLY: &str = "owner_only";
    pub const ADMIN_ONLY: &str = "admin_only";
    pub const ACCOUNT_ONLY: &str = "account_only";
    pub const SIGN_IN_REQUIRED: &str = "sign_in_required";
    pub const PASSWORD_CHANGE_REQUIRED: &str = "password_change_required";
}

/// The reasons an `auth_failed` gives.
pub mod auth {
    pub const BAD_CREDENTIALS: &str = "bad_credentials";
    pub const DISABLED: &str = "disabled";
    pub const TOO_MANY_ATTEMPTS: &str = "too_many_attempts";
    pub const BAD_SETUP_CODE: &str = "bad_setup_code";
    pub const SETUP_DONE: &str = "setup_done";
}

/// The reason of a `not_found` that names a missing account.
pub const NO_SUCH_ACCOUNT: &str = "no_such_account";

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
    AuthFailed,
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
            Kind::AuthFailed => -32009,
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
            Kind::AuthFailed => "auth_failed",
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
    /// For `too_many_attempts`: in how many seconds to try again.
    pub retry_after: Option<u64>,
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(kind: Kind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            reason: None,
            retry_after: None,
        }
    }

    /// An error of `kind` with the reason the client chooses its text by.
    pub fn because(kind: Kind, reason: &'static str, message: impl Into<String>) -> Self {
        Self {
            reason: Some(reason),
            ..Self::new(kind, message)
        }
    }

    pub fn invalid_op(reason: &'static str, message: impl Into<String>) -> Self {
        Self::because(Kind::InvalidOp, reason, message)
    }

    pub fn forbidden_because(reason: &'static str, message: impl Into<String>) -> Self {
        Self::because(Kind::Forbidden, reason, message)
    }

    pub fn auth_failed(reason: &'static str, message: impl Into<String>) -> Self {
        Self::because(Kind::AuthFailed, reason, message)
    }

    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new(Kind::Unauthorized, message)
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
            if let Some(seconds) = self.retry_after {
                data["retry_after"] = json!(seconds);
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
            (Kind::NotFound, None, None),
            (Kind::NotJoined, None, None),
            (Kind::NotFound, Some(NO_SUCH_ACCOUNT), None),
            (Kind::Forbidden, Some(forbidden::READ_ONLY), None),
            (Kind::Forbidden, Some(forbidden::OWNER_ONLY), None),
            (Kind::Conflict, None, None),
            (Kind::InvalidOp, Some(reason::NAME_TAKEN), None),
            (Kind::TooLarge, None, None),
            (Kind::Unauthorized, None, None),
            (Kind::BadFile, None, None),
            (Kind::AuthFailed, Some(auth::BAD_CREDENTIALS), None),
            (Kind::AuthFailed, Some(auth::TOO_MANY_ATTEMPTS), Some(412)),
            (Kind::InvalidOp, Some(reason::WRONG_KIND), None),
            (Kind::InvalidOp, Some(reason::BAD_EDITS), None),
            (Kind::InvalidOp, Some(reason::BAD_TEXT), None),
            (Kind::InvalidOp, Some(reason::BAD_ID), None),
            (Kind::InvalidOp, Some(reason::ID_TAKEN), None),
            (Kind::InvalidOp, Some(reason::WRONG_BLOCK), None),
            (Kind::InvalidOp, Some(reason::BAD_LINK), None),
            (Kind::InvalidOp, Some(reason::LAST_CELL), None),
        ];
        assert_eq!(errors.len(), ours.len());
        for (example, (kind, why, retry_after)) in errors.iter().zip(ours) {
            let error = ApiError {
                kind,
                message: example["message"].as_str().unwrap().to_owned(),
                reason: why,
                retry_after,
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
