use std::time::Duration;

use serde::{Deserialize, Serialize};

pub const ERROR_PORT: &str = "error";
pub const MAX_NODE_TIMEOUT_MS: u64 = 86_400_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct NodeSettings {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry: Option<Retry>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timeout_ms: Option<u64>,
    #[serde(skip_serializing_if = "OnError::is_stop")]
    pub on_error: OnError,
    #[serde(skip_serializing_if = "super::is_false")]
    pub emit_empty_success: bool,
}

impl NodeSettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(self) -> Result<(), &'static str> {
        if self
            .timeout_ms
            .is_some_and(|ms| !(1..=MAX_NODE_TIMEOUT_MS).contains(&ms))
        {
            return Err("timeout must be between 1 ms and 24 hours");
        }
        if let Some(retry) = self.retry {
            if !(1..=10).contains(&retry.max_attempts) {
                return Err("maximum attempts must be between 1 and 10");
            }
            if retry.delay_ms > retry.max_delay_ms || retry.max_delay_ms > MAX_NODE_TIMEOUT_MS {
                return Err("retry delays must be ordered and no longer than 24 hours");
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OnError {
    #[default]
    Stop,
    Continue,
    ErrorOutput,
}

impl OnError {
    fn is_stop(&self) -> bool {
        *self == Self::Stop
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Retry {
    pub max_attempts: u8,
    pub backoff: Backoff,
    pub delay_ms: u64,
    pub max_delay_ms: u64,
}

impl Default for Retry {
    fn default() -> Self {
        Self {
            max_attempts: 3,
            backoff: Backoff::Fixed,
            delay_ms: 1000,
            max_delay_ms: 60_000,
        }
    }
}

impl Retry {
    pub fn delay_after(self, attempt: i32) -> Option<Duration> {
        if attempt >= i32::from(self.max_attempts) {
            return None;
        }
        let multiplier = match self.backoff {
            Backoff::Fixed => 1,
            Backoff::Exponential => 1u64 << (attempt - 1).clamp(0, 9),
        };
        Some(Duration::from_millis(
            self.delay_ms
                .saturating_mul(multiplier)
                .min(self.max_delay_ms),
        ))
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Backoff {
    #[default]
    Fixed,
    Exponential,
}
