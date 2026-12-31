import Foundation

/// A stored spending budget, matching `/api/v1/budgets` and the local cache.
struct Budget: Codable, Identifiable, Equatable, Sendable {
    let id: String
    let provider: String
    let amount: Double
    let currency: String
    let startBalance: Double?
    let createdAt: Int64?

    init(
        id: String,
        provider: String,
        amount: Double,
        currency: String = "USD",
        startBalance: Double? = nil,
        createdAt: Int64? = nil
    ) {
        self.id = id
        self.provider = provider
        self.amount = amount
        self.currency = currency
        self.startBalance = startBalance
        self.createdAt = createdAt
    }

    enum CodingKeys: String, CodingKey {
        case id
        case provider
        case amount
        case currency
        case startBalance = "start_balance"
        case createdAt = "created_at"
    }
}

/// Evaluates per-provider budgets against a fresh summary.
///
/// The server is authoritative: when `budget_alerts` is present it is returned
/// as-is. Older servers omit the field, so the client falls back to its local
/// limit-based calculation (`limit_total - remaining`).
enum BudgetChecker {
    static func spentForProvider(summary: Summary, provider: String) -> Double? {
        var total = 0.0
        var hasData = false
        for account in summary.accounts where account.provider == provider && account.enabled {
            guard let snapshot = account.latest, snapshot.isOK else { continue }
            guard
                let limitTotal = snapshot.limitTotal,
                let remaining = snapshot.remaining,
                limitTotal.isFinite,
                remaining.isFinite
            else {
                continue
            }
            total += max(0, limitTotal - remaining)
            hasData = true
        }
        return hasData ? total : nil
    }

    static func checkBudgets(summary: Summary, budgets: [Budget]) -> [BudgetAlert] {
        if !summary.budgetAlerts.isEmpty {
            return summary.budgetAlerts
        }
        return evaluateLocalBudgets(summary: summary, budgets: budgets)
    }

    static func evaluateLocalBudgets(summary: Summary, budgets: [Budget]) -> [BudgetAlert] {
        var alerts: [BudgetAlert] = []
        for budget in budgets {
            guard budget.amount.isFinite, budget.amount > 0 else { continue }
            guard let spent = spentForProvider(summary: summary, provider: budget.provider) else {
                continue
            }
            if spent >= budget.amount {
                let message = String(
                    format: "%@ budget exceeded: %.2f / %.2f %@",
                    budget.provider,
                    spent,
                    budget.amount,
                    budget.currency
                )
                alerts.append(
                    BudgetAlert(
                        budgetID: budget.id,
                        provider: budget.provider,
                        amount: budget.amount,
                        spent: spent,
                        currency: budget.currency,
                        message: message
                    )
                )
            }
        }
        return alerts
    }
}
