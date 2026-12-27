use astraport_rebalancing::alerts::{
    AlertAction, AlertConfig, AlertMonitor, AlertSeverity, AlertThreshold, Comparison,
    MetricObservation, MetricType, MAX_THRESHOLDS_PER_CONFIG,
};
use astraport_rebalancing::RebalancingContract;
use soroban_sdk::{symbol_short, Env, String, Symbol, Vec};

fn make_threshold(
    env: &Env,
    metric: MetricType,
    asset: Symbol,
    comparison: Comparison,
    trigger_value: i128,
    enabled: bool,
) -> AlertThreshold {
    AlertThreshold {
        metric,
        comparison,
        trigger_value,
        severity: AlertSeverity::Warning,
        asset,
        label: String::from_str(env, "test"),
        enabled,
        lower_bound: None,
        upper_bound: None,
        action: AlertAction::Notify,
    }
}

#[test]
fn test_alert_check_map_lookup_matches_multiple_metrics_and_skips_missing() {
    let env = Env::default();
    let contract_id = env.register_contract(None, RebalancingContract);
    let portfolio = symbol_short!("port1");

    let mut thresholds = Vec::new(&env);
    thresholds.push_back(make_threshold(
        &env,
        MetricType::PortfolioDrift,
        symbol_short!("ALL"),
        Comparison::Above,
        500,
        true,
    ));
    thresholds.push_back(make_threshold(
        &env,
        MetricType::Balance,
        symbol_short!("USDC"),
        Comparison::Below,
        1_000,
        true,
    ));
    // Disabled threshold should not fire even if breached.
    thresholds.push_back(make_threshold(
        &env,
        MetricType::Yield,
        symbol_short!("XLM"),
        Comparison::Below,
        500,
        false,
    ));
    // Threshold with no matching observation should not fire.
    thresholds.push_back(make_threshold(
        &env,
        MetricType::AssetDrift,
        symbol_short!("BTC"),
        Comparison::Above,
        100,
        true,
    ));

    let config = AlertConfig {
        portfolio_id: portfolio.clone(),
        thresholds,
        alerts_enabled: true,
    };

    let mut observations = Vec::new(&env);
    observations.push_back(MetricObservation {
        metric: MetricType::Balance,
        asset: symbol_short!("USDC"),
        value: 250,
    });
    observations.push_back(MetricObservation {
        metric: MetricType::Yield,
        asset: symbol_short!("XLM"),
        value: 100,
    });
    observations.push_back(MetricObservation {
        metric: MetricType::PortfolioDrift,
        asset: symbol_short!("ALL"),
        value: 750,
    });

    env.as_contract(&contract_id, || {
        let monitor = AlertMonitor::new(&env);
        monitor.set_config(config);

        let fired = monitor.check(&portfolio, observations);
        assert_eq!(fired, 2);

        let history = monitor.history(&portfolio);
        assert_eq!(history.len(), 2);
        assert_eq!(history.get(0).unwrap().metric, MetricType::PortfolioDrift);
        assert_eq!(history.get(0).unwrap().observed_value, 750);
        assert_eq!(history.get(1).unwrap().metric, MetricType::Balance);
        assert_eq!(history.get(1).unwrap().observed_value, 250);
    });
}

#[test]
fn test_alert_check_duplicate_observations_first_wins() {
    let env = Env::default();
    let contract_id = env.register_contract(None, RebalancingContract);
    let portfolio = symbol_short!("port2");

    let mut thresholds = Vec::new(&env);
    thresholds.push_back(make_threshold(
        &env,
        MetricType::Balance,
        symbol_short!("USDC"),
        Comparison::Above,
        1_000,
        true,
    ));

    let config = AlertConfig {
        portfolio_id: portfolio.clone(),
        thresholds,
        alerts_enabled: true,
    };

    // First observation breaches (1500 > 1000), second does not (500).
    let mut observations = Vec::new(&env);
    observations.push_back(MetricObservation {
        metric: MetricType::Balance,
        asset: symbol_short!("USDC"),
        value: 1_500,
    });
    observations.push_back(MetricObservation {
        metric: MetricType::Balance,
        asset: symbol_short!("USDC"),
        value: 500,
    });

    env.as_contract(&contract_id, || {
        let monitor = AlertMonitor::new(&env);
        monitor.set_config(config);

        let fired = monitor.check(&portfolio, observations);
        assert_eq!(fired, 1);
        assert_eq!(
            monitor.history(&portfolio).get(0).unwrap().observed_value,
            1_500
        );
    });
}

#[test]
fn test_alert_check_scales_with_max_thresholds_and_many_observations() {
    let env = Env::default();
    let contract_id = env.register_contract(None, RebalancingContract);
    let portfolio = symbol_short!("port3");

    let asset_names = [
        "A00", "A01", "A02", "A03", "A04", "A05", "A06", "A07", "A08", "A09", "A10", "A11", "A12",
        "A13", "A14", "A15", "A16", "A17", "A18", "A19", "A20", "A21", "A22", "A23", "A24", "A25",
        "A26", "A27", "A28", "A29", "A30", "A31",
    ];

    let mut thresholds = Vec::new(&env);
    for (idx, name) in asset_names.iter().enumerate() {
        thresholds.push_back(make_threshold(
            &env,
            MetricType::AssetDrift,
            Symbol::new(&env, name),
            Comparison::Above,
            500,
            true,
        ));
        if idx as u32 + 1 == MAX_THRESHOLDS_PER_CONFIG {
            break;
        }
    }

    // Supply 64 observations (32 matching AssetDrift + 32 unrelated Balance).
    let mut observations = Vec::new(&env);
    for (idx, name) in asset_names.iter().enumerate() {
        observations.push_back(MetricObservation {
            metric: MetricType::Balance,
            asset: Symbol::new(&env, name),
            value: 10_000,
        });
        observations.push_back(MetricObservation {
            metric: MetricType::AssetDrift,
            asset: Symbol::new(&env, name),
            // Fire on even indices only (16 total).
            value: if idx % 2 == 0 { 600 } else { 100 },
        });
    }

    let config = AlertConfig {
        portfolio_id: portfolio.clone(),
        thresholds,
        alerts_enabled: true,
    };

    env.as_contract(&contract_id, || {
        let monitor = AlertMonitor::new(&env);
        monitor.set_config(config);

        env.budget().reset_default();
        let fired = monitor.check(&portfolio, observations);
        assert_eq!(fired, 16);
    });
}
