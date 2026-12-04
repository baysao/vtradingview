//! Env-driven configuration for the sync service.
//!
//! `SYNC_FIREANT_ACCOUNTS` is a secret: its value (usernames AND passwords) must never
//! be logged, captured, or written anywhere. Error messages name the account index,
//! never the credentials.

/// One parsed FireAnt account.
#[derive(Debug, Clone)]
pub struct Account {
    pub username: String,
    pub password: String,
}

/// Errors from parsing `SYNC_FIREANT_ACCOUNTS`. Carries the offending index only.
#[derive(Debug, PartialEq)]
pub struct AccountsError {
    pub index: usize,
    pub reason: &'static str,
}

impl std::fmt::Display for AccountsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "SYNC_FIREANT_ACCOUNTS account #{}: {}",
            self.index + 1,
            self.reason
        )
    }
}

/// Parses "user1:pass1|user2:pass2". Strict: empty accounts or a missing colon are
/// refused with the index named. The message never contains any credential text.
pub fn parse_accounts(spec: &str) -> Result<Vec<Account>, AccountsError> {
    let mut accounts = Vec::new();
    for (index, part) in spec.split('|').enumerate() {
        if part.is_empty() {
            return Err(AccountsError {
                index,
                reason: "username or password is empty",
            });
        }
        let Some((username, password)) = part.split_once(':') else {
            return Err(AccountsError {
                index,
                reason: "missing ':' between username and password",
            });
        };
        // Trim: systemd's EnvironmentFile delivered the host value with a trailing
        // newline inside the last line's value (11-03), so the password reached
        // FireAnt as "…\n" and every login failed. Whitespace is never meaningful.
        let username = username.trim();
        let password = password.trim();
        if username.is_empty() || password.is_empty() {
            return Err(AccountsError {
                index,
                reason: "username or password is empty",
            });
        }
        accounts.push(Account {
            username: username.to_string(),
            password: password.to_string(),
        });
    }
    if accounts.is_empty() {
        return Err(AccountsError {
            index: 0,
            reason: "no accounts given",
        });
    }
    Ok(accounts)
}

#[derive(Debug, Clone)]
pub struct Config {
    pub accounts: Vec<Account>,
    /// Seconds between poll cycles (default 10).
    pub poll_interval_secs: u64,
    /// e.g. redis://127.0.0.1:6379 — the stock job writes its shared rings here.
    pub redis_url: String,
    pub rustrak_dsn: Option<String>,
    pub rustrak_environment: Option<String>,
}

impl Config {
    /// Reads the environment. `SYNC_FIREANT_ACCOUNTS` must be present and valid.
    pub fn from_env() -> Result<Self, String> {
        let spec = std::env::var("SYNC_FIREANT_ACCOUNTS")
            .map_err(|_| "SYNC_FIREANT_ACCOUNTS is not set".to_string())?;
        let accounts = parse_accounts(&spec).map_err(|e| e.to_string())?;
        Ok(Self {
            accounts,
            poll_interval_secs: std::env::var("POLL_INTERVAL_SECS")
                .ok()
                .and_then(|v| v.parse().ok())
                .unwrap_or(10),
            redis_url: std::env::var("REDIS_URL")
                .unwrap_or_else(|_| "redis://127.0.0.1:6379".to_string()),
            rustrak_dsn: std::env::var("RUSTRAK_DSN_SYNC_FIREANT").ok(),
            rustrak_environment: std::env::var("RUSTRAK_ENVIRONMENT").ok(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_two_accounts() {
        let accounts = parse_accounts("user1:pass1|user2:pass2").unwrap();
        assert_eq!(accounts.len(), 2);
        assert_eq!(accounts[0].username, "user1");
        assert_eq!(accounts[1].password, "pass2");
    }

    #[test]
    fn missing_colon_refuses_with_index() {
        let err = parse_accounts("user1:pass1|no-colon-here").unwrap_err();
        assert_eq!(err.index, 1);
        assert_eq!(err.reason, "missing ':' between username and password");
    }

    #[test]
    fn empty_part_refuses() {
        let err = parse_accounts("user1:pass1||user3:pass3").unwrap_err();
        assert_eq!(err.index, 1);
        assert_eq!(err.reason, "username or password is empty");
    }

    #[test]
    fn error_message_never_carries_credentials() {
        let err = parse_accounts("secretuser:secretpass|malformed").unwrap_err();
        assert!(!err.to_string().contains("secretuser"));
        assert!(!err.to_string().contains("secretpass"));
    }
}
