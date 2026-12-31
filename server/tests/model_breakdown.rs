//! Server-side model breakdown tests (Phase 5).

use llm_stats_server::model_breakdown::{calculate_model_breakdown, ModelBreakdownItem};
use llm_stats_server::providers::{ModelUsage, Unit};

#[test]
fn breakdown_sorts_descending_and_computes_share_percentages() {
    let models = vec![
        ModelUsage {
            model_name: "MiniMax-M1".to_string(),
            usage: 20.0,
            unit: Unit::Percent,
        },
        ModelUsage {
            model_name: "MiniMax-M2.7".to_string(),
            usage: 80.0,
            unit: Unit::Percent,
        },
    ];

    let breakdown = calculate_model_breakdown(&models);

    assert_eq!(
        breakdown,
        vec![
            ModelBreakdownItem {
                model_name: "MiniMax-M2.7".to_string(),
                usage: 80.0,
                unit: "PERCENT".to_string(),
                share_percentage: 80.0,
            },
            ModelBreakdownItem {
                model_name: "MiniMax-M1".to_string(),
                usage: 20.0,
                unit: "PERCENT".to_string(),
                share_percentage: 20.0,
            },
        ]
    );
}

#[test]
fn breakdown_of_empty_input_is_empty() {
    assert!(calculate_model_breakdown(&[]).is_empty());
}

#[test]
fn breakdown_drops_zero_and_non_finite_usage() {
    let models = vec![
        ModelUsage {
            model_name: "idle".to_string(),
            usage: 0.0,
            unit: Unit::Percent,
        },
        ModelUsage {
            model_name: "nan".to_string(),
            usage: f64::NAN,
            unit: Unit::Tokens,
        },
        ModelUsage {
            model_name: "infinite".to_string(),
            usage: f64::INFINITY,
            unit: Unit::Tokens,
        },
    ];

    assert!(calculate_model_breakdown(&models).is_empty());
}

#[test]
fn breakdown_excludes_zero_usage_rows_from_shares() {
    let models = vec![
        ModelUsage {
            model_name: "used".to_string(),
            usage: 25.0,
            unit: Unit::Credits,
        },
        ModelUsage {
            model_name: "unused".to_string(),
            usage: 0.0,
            unit: Unit::Credits,
        },
    ];

    let breakdown = calculate_model_breakdown(&models);

    assert_eq!(breakdown.len(), 1);
    assert_eq!(breakdown[0].model_name, "used");
    assert!((breakdown[0].share_percentage - 100.0).abs() < 1e-6);
}
