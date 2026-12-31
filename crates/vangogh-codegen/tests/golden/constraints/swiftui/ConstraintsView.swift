import SwiftUI

struct ConstraintsView: View {
    var body: some View {
        // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
        ZStack(alignment: .topLeading) {
            Rectangle()
                .fill(Color(red: 0.078, green: 0.451, blue: 0.902))
                .frame(width: 40, height: 20)
                .offset(x: 10, y: 10)
            // Constraints are not exported to SwiftUI; positioned from the top-left.
            Rectangle()
                .fill(Color(red: 0.078, green: 0.451, blue: 0.902))
                .frame(width: 50, height: 20)
                .offset(x: 240, y: 170)
            // Constraints are not exported to SwiftUI; positioned from the top-left.
            Rectangle()
                .fill(Color(red: 0.078, green: 0.451, blue: 0.902))
                .frame(width: 40, height: 20)
                .offset(x: 130, y: 90)
            // Constraints are not exported to SwiftUI; positioned from the top-left.
            Rectangle()
                .fill(Color(red: 0.078, green: 0.451, blue: 0.902))
                .frame(width: 260, height: 10)
                .offset(x: 20, y: 140)
            // Constraints are not exported to SwiftUI; positioned from the top-left.
            Rectangle()
                .fill(Color(red: 0.078, green: 0.451, blue: 0.902))
                .frame(width: 60, height: 30)
                .offset(x: 60, y: 40)
            // Constraints are not exported to SwiftUI; positioned from the top-left.
            Rectangle()
                .fill(Color(red: 0.078, green: 0.451, blue: 0.902))
                .frame(width: 300, height: 10)
                .offset(x: 0, y: 190)
            VStack(alignment: .leading, spacing: 4) {
                Rectangle()
                    .fill(Color(red: 0.176, green: 0.616, blue: 0.471))
                    .frame(maxWidth: .infinity, minHeight: 12, maxHeight: 12)
                Rectangle()
                    .fill(Color(red: 0.176, green: 0.616, blue: 0.471))
                    .frame(width: 30, height: 12)
            }
            .padding(10)
            .frame(width: 120, alignment: .topLeading)
            .overlay(alignment: .topLeading) {
                // Constraints are not exported to SwiftUI; positioned from the top-left.
                Ellipse()
                    .fill(Color(red: 0.961, green: 0.651, blue: 0.137))
                    .frame(width: 10, height: 10)
                    .offset(x: 100, y: 2)
            }
            .background(Color(red: 0.961, green: 0.961, blue: 0.969))
            .overlay {
                Rectangle().strokeBorder(Color(red: 0.843, green: 0.216, blue: 0.247), lineWidth: 4)
            }
            .offset(x: 160, y: 10)
        }
        .frame(width: 300, height: 200, alignment: .topLeading)
        .background(Color.white)
    }
}

#Preview {
    ConstraintsView()
}
