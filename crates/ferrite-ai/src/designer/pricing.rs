//! Token usage and a running cost estimate from per-model list prices.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// List prices in US dollars per million tokens.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    /// 5-minute cache writes (1.25x input).
    pub cache_write: f64,
    pub cache_read: f64,
}

impl Price {
    const fn new(input: f64, output: f64, cache_read: f64) -> Price {
        Price { input, output, cache_write: input * 1.25, cache_read }
    }
}

// Longest prefix first. Prices as published for each model (USD/MTok).
const PRICES: &[(&str, Price)] = &[
    ("claude-opus-5-5", Price::new(4.0, 20.0, 0.20)),
    ("claude-opus-5", Price::new(5.0, 25.0, 0.50)),
    ("claude-opus-4-8", Price::new(5.0, 25.0, 0.50)),
    ("claude-opus-4-7", Price::new(5.0, 25.0, 0.50)),
    ("claude-opus-4-6", Price::new(5.0, 25.0, 0.50)),
    ("claude-fable-5-2", Price::new(8.0, 40.0, 0.20)),
    ("claude-mythos-5-2", Price::new(8.0, 40.0, 0.20)),
    ("claude-fable-5-1", Price::new(10.0, 50.0, 0.25)),
    ("claude-mythos-5-1", Price::new(10.0, 50.0, 0.25)),
    ("claude-fable-5", Price::new(10.0, 50.0, 1.00)),
    ("claude-mythos-5", Price::new(10.0, 50.0, 1.00)),
    ("claude-sonnet-5-5", Price::new(2.0, 10.0, 0.10)),
    ("claude-sonnet-5", Price::new(2.0, 10.0, 0.20)),
    ("claude-sonnet-4-6", Price::new(3.0, 15.0, 0.30)),
    ("claude-haiku-5-5", Price::new(0.10, 0.50, 0.01)),
    ("claude-haiku-4-5", Price::new(1.0, 5.0, 0.10)),
];

/// The list price of a model, and whether it is known (unknown models are
/// estimated at Claude Opus 5.5's price).
pub fn price_for(model: &str) -> (Price, bool) {
    PRICES
        .iter()
        .filter(|(p, _)| model.starts_with(p))
        .max_by_key(|(p, _)| p.len())
        .map(|(_, price)| (*price, true))
        .unwrap_or((PRICES[0].1, false))
}

/// Token counts of one request (or a running total).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    /// Uncached input tokens.
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_creation_input_tokens: u64,
    pub cache_read_input_tokens: u64,
}

impl Usage {
    /// Read the API's `usage` object (missing fields are 0).
    pub fn from_json(v: &Value) -> Usage {
        let g = |k: &str| v.get(k).and_then(Value::as_u64).unwrap_or(0);
        Usage {
            input_tokens: g("input_tokens"),
            output_tokens: g("output_tokens"),
            cache_creation_input_tokens: g("cache_creation_input_tokens"),
            cache_read_input_tokens: g("cache_read_input_tokens"),
        }
    }

    /// Fields present in `v` replace these (streaming sends the input side
    /// in message_start and the final counts in message_delta).
    pub fn merge_json(&mut self, v: &Value) {
        let set = |k: &str, f: &mut u64| {
            if let Some(n) = v.get(k).and_then(Value::as_u64) {
                *f = n;
            }
        };
        set("input_tokens", &mut self.input_tokens);
        set("output_tokens", &mut self.output_tokens);
        set("cache_creation_input_tokens", &mut self.cache_creation_input_tokens);
        set("cache_read_input_tokens", &mut self.cache_read_input_tokens);
    }

    pub fn add(&mut self, o: &Usage) {
        self.input_tokens += o.input_tokens;
        self.output_tokens += o.output_tokens;
        self.cache_creation_input_tokens += o.cache_creation_input_tokens;
        self.cache_read_input_tokens += o.cache_read_input_tokens;
    }

    /// Total prompt size (uncached + cache writes + cache reads).
    pub fn prompt_tokens(&self) -> u64 {
        self.input_tokens + self.cache_creation_input_tokens + self.cache_read_input_tokens
    }

    pub fn cost(&self, p: &Price) -> f64 {
        (self.input_tokens as f64 * p.input
            + self.output_tokens as f64 * p.output
            + self.cache_creation_input_tokens as f64 * p.cache_write
            + self.cache_read_input_tokens as f64 * p.cache_read)
            / 1_000_000.0
    }
}

/// The cost of one response: per attempt from `usage.iterations` when the
/// API reports them (server-side fallbacks bill each model at its own
/// price), else the top-level usage at the serving model's price.
pub fn response_cost(model: &str, usage: &Usage, iterations: &[Value], override_price: Option<Price>) -> f64 {
    if let Some(p) = override_price {
        return usage.cost(&p);
    }
    if !iterations.is_empty() {
        return iterations
            .iter()
            .map(|it| {
                let m = it.get("model").and_then(Value::as_str).unwrap_or(model);
                Usage::from_json(it).cost(&price_for(m).0)
            })
            .sum();
    }
    usage.cost(&price_for(model).0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prices() {
        assert_eq!(price_for("claude-opus-5-5").0.input, 4.0);
        assert_eq!(price_for("claude-opus-5").0.input, 5.0);
        assert_eq!(price_for("claude-opus-5-20261001").0.output, 25.0);
        assert!(!price_for("something-else").1);
        let u = Usage { input_tokens: 1000, output_tokens: 500, cache_creation_input_tokens: 2000, cache_read_input_tokens: 10_000 };
        let c = u.cost(&price_for("claude-opus-5-5").0);
        assert!((c - (0.004 + 0.010 + 0.010 + 0.002)).abs() < 1e-9, "{c}");
    }
}
