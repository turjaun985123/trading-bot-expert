//! Binance Spot **testnet-only** adapter foundation.
//!
//! Owner gate decision 2026-12-19: crypto first, Binance testnet, other
//! market adapters later. Public market-data types and endpoint config
//! only: no API keys, no signed requests, and live endpoints are
//! unreachable — the single default base URL is the Spot testnet and
//! there is deliberately no live URL constant in this crate. Enabling
//! live trading requires a future explicit owner approval step.

use tbe_core::Broker;

/// Binance Spot testnet REST base URL (public market data).
pub const TESTNET_BASE_URL: &str = "https://testnet.binance.vision";

#[derive(Debug, Clone, Copy, Default)]
pub struct BinanceTestnet;

impl BinanceTestnet {
    pub fn base_url(&self) -> &'static str {
        TESTNET_BASE_URL
    }

    pub fn klines_url(&self, symbol: &str, interval: &str, limit: u32) -> String {
        format!(
            "{}/api/v3/klines?symbol={}&interval={}&limit={}",
            self.base_url(),
            symbol,
            interval,
            limit
        )
    }
}

impl Broker for BinanceTestnet {
    fn name(&self) -> &'static str {
        "binance-spot-testnet"
    }

    fn is_testnet(&self) -> bool {
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_testnet_url() {
        let b = BinanceTestnet;
        assert!(b.is_testnet());
        assert!(b
            .klines_url("BTCUSDT", "1m", 10)
            .starts_with(TESTNET_BASE_URL));
    }
}

// Foundation modules (Step 2, 100-agent wave).
pub mod bn_error_code;
pub mod bn_interval;
pub mod bn_kline_row;
pub mod bn_rate_limit;
pub mod bn_symbol_filters;
pub mod prop_url;
