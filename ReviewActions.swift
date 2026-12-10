import SwiftUI

struct ReviewActions: View {
    let approved: Bool
    let archived: Bool
    let busy: Bool
    let submit: (String, String) -> Void

    private enum Mode {
        case idle
        case confirmApprove
    }

    @PanelState private var mode: Mode = .idle
    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            switch mode {
            case .idle:
                idleRow
            case .confirmApprove:
                confirmView
            }
        }
        .font(.system(size: 12))
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.vertical, 2)
    }

    private var idleRow: some View {
        HStack(spacing: 8) {
            if !approved {
                Button("검토 완료") { mode = .confirmApprove }
                    .buttonStyle(MonoButtonStyle(prominent: true))
            }
            if archived {
                Button("복원") { send("restore", "") }
                    .buttonStyle(MonoButtonStyle())
            } else {
                Button("보관") { send("archive", "") }
                    .buttonStyle(MonoButtonStyle())
            }
        }
        .disabled(busy)
    }

    private var confirmView: some View {
        VStack(alignment: .leading, spacing: 8) {
            Text("승인 후 보관합니다. 원본 코드는 변경되지 않습니다.")
                .foregroundStyle(.primary)
                .fixedSize(horizontal: false, vertical: true)
            HStack(spacing: 8) {
                Button("취소") { mode = .idle }
                    .buttonStyle(MonoButtonStyle())
                Button("승인 확인") { send("approve", "") }
                    .buttonStyle(MonoButtonStyle(prominent: true))
            }
            .disabled(busy)
        }
    }

    private func send(_ kind:String,_ payload:String) {
        guard !busy else {return}
        submit(kind, payload)
    }
}

private struct MonoButtonStyle: ButtonStyle {
    var prominent: Bool = false
    @Environment(\.isEnabled) private var isEnabled

    func makeBody(configuration: Configuration) -> some View {
        configuration.label
            .font(.system(size: 12))
            .lineLimit(1)
            .frame(maxWidth: .infinity, minHeight: 24)
            .foregroundStyle(prominent ? AnyShapeStyle(.background) : AnyShapeStyle(.primary))
            .background(
                RoundedRectangle(cornerRadius: 6)
                    .fill(prominent ? Color.primary : Color.clear)
            )
            .overlay(
                RoundedRectangle(cornerRadius: 6)
                    .stroke(Color.primary.opacity(0.25), lineWidth: 0.5)
            )
            .contentShape(RoundedRectangle(cornerRadius: 6))
            .opacity(isEnabled ? (configuration.isPressed ? 0.7 : 1) : 0.4)
    }
}
