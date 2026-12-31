import SwiftUI

struct DashboardView: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack(alignment: .center, spacing: 0) {
                Rectangle()
                    .fill(Color(red: 0.078, green: 0.451, blue: 0.902))
                    .frame(width: 32, height: 32)
                Spacer(minLength: 0)
                Text(verbatim: "Overview")
                    .font(.custom("Geist", size: 18))
                    .fontWeight(.semibold)
                    .foregroundStyle(Color(red: 0.067, green: 0.067, blue: 0.067))
                    .fixedSize()
                Spacer(minLength: 0)
                Ellipse()
                    .fill(Color(red: 0.961, green: 0.651, blue: 0.137))
                    .frame(width: 32, height: 32)
            }
            .frame(maxWidth: .infinity, minHeight: 40, maxHeight: 40, alignment: .leading)
            HStack(alignment: .top, spacing: 8) {
                RoundedRectangle(cornerRadius: 12, style: .circular)
                    .fill(Color.white)
                    .frame(maxWidth: .infinity, minHeight: 80, maxHeight: 80)
                RoundedRectangle(cornerRadius: 12, style: .circular)
                    .fill(Color(red: 0.933, green: 0.957, blue: 1))
                    .frame(maxWidth: .infinity, minHeight: 80, maxHeight: 80)
                RoundedRectangle(cornerRadius: 12, style: .circular)
                    .fill(Color.white)
                    .frame(minWidth: 100, maxWidth: 100, maxHeight: .infinity)
            }
            .fixedSize(horizontal: false, vertical: true)
            .frame(maxWidth: .infinity, alignment: .topLeading)
            .overlay(alignment: .topLeading) {
                // Constraints are not exported to SwiftUI; positioned from the top-left.
                Ellipse()
                    .fill(Color(red: 0.843, green: 0.216, blue: 0.247))
                    .frame(width: 12, height: 12)
                    .offset(x: 345, y: -6)
            }
            // Wrapping is not exported; use a flow Layout for wrapping rows.
            HStack(alignment: .top, spacing: 8) {
                RoundedRectangle(cornerRadius: 14, style: .circular)
                    .fill(Color(red: 0.91, green: 0.91, blue: 0.929))
                    .frame(width: 90, height: 28)
                RoundedRectangle(cornerRadius: 14, style: .circular)
                    .fill(Color(red: 0.91, green: 0.91, blue: 0.929))
                    .frame(width: 120, height: 28)
                RoundedRectangle(cornerRadius: 14, style: .circular)
                    .fill(Color(red: 0.91, green: 0.91, blue: 0.929))
                    .frame(width: 70, height: 28)
                RoundedRectangle(cornerRadius: 14, style: .circular)
                    .fill(Color(red: 0.91, green: 0.91, blue: 0.929))
                    .frame(width: 110, height: 28)
                RoundedRectangle(cornerRadius: 14, style: .circular)
                    .fill(Color(red: 0.91, green: 0.91, blue: 0.929))
                    .frame(width: 100, height: 28)
            }
            .frame(maxWidth: .infinity, alignment: .topLeading)
            VStack(alignment: .center, spacing: 4) {
                Text(verbatim: "Last sync")
                    .font(.custom("Geist", size: 13))
                    .foregroundStyle(Color(red: 0.42, green: 0.42, blue: 0.42))
                    .fixedSize()
                Text(verbatim: "2 minutes ago")
                    .font(.custom("Geist", size: 15))
                    .fontWeight(.medium)
                    .foregroundStyle(Color(red: 0.067, green: 0.067, blue: 0.067))
                    .fixedSize()
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .frame(maxWidth: 400, maxHeight: .infinity, alignment: .bottom)
            .background(Color.white)
        }
        .padding(16)
        .frame(width: 393, height: 600, alignment: .topLeading)
        .background(Color(red: 0.969, green: 0.969, blue: 0.973))
    }
}

#Preview {
    DashboardView()
}
