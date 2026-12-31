import SwiftUI

struct LoginView: View {
    var body: some View {
        // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
        ZStack(alignment: .topLeading) {
            Text(verbatim: "Welcome back")
                .font(.custom("Geist", size: 28))
                .fontWeight(.semibold)
                .foregroundStyle(Color(red: 0.067, green: 0.067, blue: 0.067))
                .fixedSize()
                .offset(x: 24, y: 96)
            Text(verbatim: "Sign in to continue to vanGogh")
                .font(.custom("Geist", size: 16))
                .foregroundStyle(Color(red: 0.42, green: 0.42, blue: 0.42))
                .fixedSize()
                .offset(x: 24, y: 138)
            // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
            ZStack(alignment: .topLeading) {
                Text(verbatim: "you@example.com")
                    .font(.custom("Geist", size: 16))
                    .foregroundStyle(Color(red: 0.604, green: 0.604, blue: 0.627))
                    .fixedSize()
                    .offset(x: 16, y: 14)
            }
            .frame(width: 345, height: 48, alignment: .topLeading)
            .background(Color(red: 0.961, green: 0.961, blue: 0.969), in: RoundedRectangle(cornerRadius: 10, style: .circular))
            .overlay {
                RoundedRectangle(cornerRadius: 10, style: .circular).strokeBorder(Color(red: 0.878, green: 0.878, blue: 0.898), lineWidth: 1)
            }
            .offset(x: 24, y: 190)
            // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
            ZStack(alignment: .topLeading) {
                Text(verbatim: "Password")
                    .font(.custom("Geist", size: 16))
                    .foregroundStyle(Color(red: 0.604, green: 0.604, blue: 0.627))
                    .fixedSize()
                    .offset(x: 16, y: 14)
            }
            .frame(width: 345, height: 48, alignment: .topLeading)
            .background(Color(red: 0.961, green: 0.961, blue: 0.969), in: RoundedRectangle(cornerRadius: 10, style: .circular))
            .overlay {
                RoundedRectangle(cornerRadius: 10, style: .circular).strokeBorder(Color(red: 0.878, green: 0.878, blue: 0.898), lineWidth: 1)
            }
            .offset(x: 24, y: 254)
            // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
            ZStack(alignment: .topLeading) {
                Text(verbatim: "Sign in")
                    .font(.custom("Geist", size: 16))
                    .fontWeight(.semibold)
                    .multilineTextAlignment(.center)
                    .foregroundStyle(Color.white)
                    .fixedSize()
                    .offset(x: 145, y: 14)
            }
            .frame(width: 345, height: 48, alignment: .topLeading)
            .background(Color(red: 0.078, green: 0.451, blue: 0.902), in: RoundedRectangle(cornerRadius: 12, style: .circular))
            .offset(x: 24, y: 334)
        }
        .frame(width: 393, height: 852, alignment: .topLeading)
        .background(Color.white)
        .clipped()
    }
}

#Preview {
    LoginView()
}
