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

/// Reads the alerts evaluated by the server for a fresh summary.
enum BudgetChecker {
    static func checkBudgets(summary: Summary) -> [BudgetAlert] {
        summary.budgetAlerts
    }
}
