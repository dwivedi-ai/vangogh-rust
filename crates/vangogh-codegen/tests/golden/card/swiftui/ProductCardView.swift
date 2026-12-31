import SwiftUI

struct ProductCardView: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            RoundedRectangle(cornerRadius: 12, style: .circular)
                .fill(LinearGradient(stops: [.init(color: Color(red: 0.482, green: 0.38, blue: 1), location: 0), .init(color: Color(red: 0.078, green: 0.451, blue: 0.902), location: 1)], startPoint: UnitPoint(x: 0.146, y: 0.146), endPoint: UnitPoint(x: 0.854, y: 0.854)))
                .frame(maxWidth: .infinity, minHeight: 160, maxHeight: 160)
            Text(verbatim: "vanGogh Pro")
                .font(.custom("Geist", size: 24))
                .fontWeight(.bold)
                .foregroundStyle(Color(red: 0.067, green: 0.067, blue: 0.067))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .topLeading)
                .accessibilityAddTraits(.isHeader)
            // Line height 20 approximated with line spacing.
            Text(verbatim: "Design with an AI that edits through the same commands you do.")
                .font(.custom("Geist", size: 14))
                .lineSpacing(3.2)
                .foregroundStyle(Color(red: 0.333, green: 0.333, blue: 0.333))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .topLeading)
            HStack(alignment: .center, spacing: 12) {
                Text(verbatim: "$12/mo")
                    .font(.custom("Geist", size: 20))
                    .fontWeight(.semibold)
                    .foregroundStyle(Color(red: 0.067, green: 0.067, blue: 0.067))
                    .fixedSize()
                Button(action: {}) {
                    HStack(alignment: .center, spacing: 0) {
                        Text(verbatim: "Get started")
                            .font(.custom("Geist", size: 15))
                            .fontWeight(.semibold)
                            .foregroundStyle(Color.white)
                            .fixedSize()
                    }
                    .padding(.horizontal, 20)
                    .padding(.vertical, 12)
                    .frame(maxWidth: .infinity)
                    .background(Color(red: 0.078, green: 0.451, blue: 0.902), in: RoundedRectangle(cornerRadius: 8, style: .circular))
                }
                .buttonStyle(.plain)
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
        .padding(24)
        .frame(width: 320, alignment: .topLeading)
        .background(Color.white, in: RoundedRectangle(cornerRadius: 16, style: .circular))
        .clipShape(RoundedRectangle(cornerRadius: 16, style: .circular))
        .background {
            RoundedRectangle(cornerRadius: 16, style: .circular).inset(by: 4)
                .fill(Color.black.opacity(0.12))
                .blur(radius: 12)
                .offset(x: 0, y: 8)
        }
    }
}

#Preview {
    ProductCardView()
}
