import SwiftUI

/// Manual provider ordering shared by the popover and the badge.
///
/// The custom order is persisted in `AppSettings`; an empty list falls back to
/// the factory `ProviderCatalog.order` and can be restored with Reset.
struct ProviderOrderView: View {
    @Bindable var model: StatusViewModel
    @Environment(\.dismiss) private var dismiss

    private var displayOrder: [String] {
        if model.providerOrder.isEmpty {
            return ProviderCatalog.order
        }
        return ProviderCatalog.sortedProviders(
            present: Set(ProviderCatalog.order),
            customOrder: model.providerOrder
        )
    }

    var body: some View {
        NavigationStack {
            VStack(spacing: 0) {
                List {
                    ForEach(Array(displayOrder.enumerated()), id: \.element) { index, provider in
                        HStack(spacing: 10) {
                            Image(systemName: "line.3.horizontal")
                                .foregroundStyle(.tertiary)
                            ProviderIconView(
                                provider: provider,
                                color: ProviderCatalog.accent(for: provider),
                                size: 16
                            )
                            Text(ProviderCatalog.title(for: provider))
                            Spacer()
                            Button {
                                moveUp(index)
                            } label: {
                                Image(systemName: "chevron.up")
                            }
                            .buttonStyle(.borderless)
                            .disabled(index == 0)
                            .help("Move up")
                            Button {
                                moveDown(index)
                            } label: {
                                Image(systemName: "chevron.down")
                            }
                            .buttonStyle(.borderless)
                            .disabled(index == displayOrder.count - 1)
                            .help("Move down")
                        }
                    }
                    .onMove(perform: move)
                }
                Divider()
                HStack {
                    Button("Reset") {
                        model.resetProviderOrder()
                    }
                    .disabled(model.providerOrder.isEmpty)
                    Spacer()
                    Button("Done") {
                        dismiss()
                    }
                    .keyboardShortcut(.defaultAction)
                }
                .padding()
            }
            .frame(minWidth: 360, minHeight: 460)
            .navigationTitle("Provider Order")
        }
    }

    private func move(from source: IndexSet, to destination: Int) {
        var newOrder = displayOrder
        newOrder.move(fromOffsets: source, toOffset: destination)
        model.setProviderOrder(newOrder)
    }

    private func moveUp(_ index: Int) {
        guard index > 0 else { return }
        var newOrder = displayOrder
        let item = newOrder.remove(at: index)
        newOrder.insert(item, at: index - 1)
        model.setProviderOrder(newOrder)
    }

    private func moveDown(_ index: Int) {
        guard index < displayOrder.count - 1 else { return }
        var newOrder = displayOrder
        let item = newOrder.remove(at: index)
        newOrder.insert(item, at: index + 1)
        model.setProviderOrder(newOrder)
    }
}
