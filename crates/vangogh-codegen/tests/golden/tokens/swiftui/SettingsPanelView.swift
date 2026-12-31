import SwiftUI

struct SettingsPanelView: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 12 /* space/md */) {
            Text(verbatim: "Notifications")
                .font(.custom("Geist", size: 17 /* font/size/title */))
                .fontWeight(.semibold)
                .foregroundStyle(Color.colorTextPrimary)
                .fixedSize()
            Button(action: {}) {
                RoundedRectangle(cornerRadius: 8 /* radius/md */, style: .circular)
                    .fill(Color.colorActionPrimary)
                    .overlay {
                        RoundedRectangle(cornerRadius: 8 /* radius/md */, style: .circular).strokeBorder(Color.colorActionPrimaryPressed, lineWidth: 1)
                    }
                    .frame(maxWidth: .infinity, minHeight: 44, maxHeight: 44)
                    .compositingGroup()
                    .shadow(color: Color.shadowFocus, radius: 3, x: 0, y: 2)
                    .accessibilityLabel("Save settings")
            }
            .buttonStyle(.plain)
            Switch(checked: true, label: "Email alerts", size: .md)
                .frame(width: 52, height: 32)
        }
        .padding(16 /* space/lg */)
        .frame(width: 320, alignment: .topLeading)
        .background(Color.colorBgSurface, in: RoundedRectangle(cornerRadius: 12 /* radius/lg */, style: .circular))
    }
}

#Preview {
    SettingsPanelView()
}
