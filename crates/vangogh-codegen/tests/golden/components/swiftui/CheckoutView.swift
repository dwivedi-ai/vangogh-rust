import SwiftUI

struct CheckoutView: View {
    var body: some View {
        VStack(alignment: .leading, spacing: 16) {
            ZStack(alignment: .topLeading) {
                Rectangle()
                    .fill(Color.white)
                    .frame(width: 16, height: 16)
                Text(verbatim: "Pay now")
                    .font(.custom("Geist", size: 16))
                    .foregroundStyle(Color.white)
                    .fixedSize()
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .background(Color(red: 0.145, green: 0.388, blue: 0.922), in: RoundedRectangle(cornerRadius: 8, style: .circular))
            .clipShape(RoundedRectangle(cornerRadius: 8, style: .circular))
            ZStack(alignment: .topLeading) {
                Text(verbatim: "Cancel")
                    .font(.custom("Geist", size: 16))
                    .foregroundStyle(Color(red: 0.067, green: 0.094, blue: 0.153))
                    .fixedSize()
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .background(Color(red: 0.898, green: 0.906, blue: 0.922), in: RoundedRectangle(cornerRadius: 8, style: .circular))
            .clipShape(RoundedRectangle(cornerRadius: 8, style: .circular))
            ZStack(alignment: .topLeading) {
                Text(verbatim: "Button")
                    .font(.custom("Geist", size: 16))
                    .foregroundStyle(Color.white)
                    .fixedSize()
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)
            .background(Color(red: 0.863, green: 0.149, blue: 0.149), in: RoundedRectangle(cornerRadius: 8, style: .circular))
            .clipShape(RoundedRectangle(cornerRadius: 8, style: .circular))
        }
        .padding(16)
        .frame(width: 390, height: 300, alignment: .topLeading)
        .background(Color.white)
        .clipped()
    }
}

#Preview {
    CheckoutView()
}
