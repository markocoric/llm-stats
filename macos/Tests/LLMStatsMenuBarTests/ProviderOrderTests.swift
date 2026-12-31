import XCTest

@testable import LLMStatsMenuBar

final class ProviderOrderTests: XCTestCase {
    func testCustomOrderOverridesFactoryOrder() {
        let present: Set<String> = ["ollama", "deepseek", "kimi"]
        let custom = ["kimi", "deepseek", "ollama"]

        XCTAssertEqual(
            ProviderCatalog.sortedProviders(present: present, customOrder: custom),
            ["kimi", "deepseek", "ollama"]
        )
    }

    func testEmptyCustomOrderUsesFactoryOrder() {
        let present: Set<String> = ["kimi", "ollama", "deepseek"]

        XCTAssertEqual(
            ProviderCatalog.sortedProviders(present: present, customOrder: []),
            ["ollama", "deepseek", "kimi"]
        )
    }

    func testUnknownProvidersSortLast() {
        let present: Set<String> = ["ollama", "zzz_provider", "aaa_provider"]

        XCTAssertEqual(
            ProviderCatalog.sortedProviders(present: present, customOrder: ["ollama"]),
            ["ollama", "aaa_provider", "zzz_provider"]
        )
    }

    func testCustomOrderProvidersNotPresentAreOmitted() {
        let present: Set<String> = ["deepseek", "kimi"]
        let custom = ["ollama", "kimi", "deepseek"]

        XCTAssertEqual(
            ProviderCatalog.sortedProviders(present: present, customOrder: custom),
            ["kimi", "deepseek"]
        )
    }
}
