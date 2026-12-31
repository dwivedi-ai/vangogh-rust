import SwiftUI

struct EdgeCasesView: View {
    var body: some View {
        // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
        ZStack(alignment: .topLeading) {
            Text(verbatim: "Quotes \"double\" & 'single'")
                .font(.custom("Geist", size: 14))
                .foregroundStyle(Color(red: 0.067, green: 0.067, blue: 0.067))
                .fixedSize()
                .accessibilityLabel("A \"quoted\" label & more")
                .offset(x: 16, y: 16)
            Text(verbatim: "<script>alert('x')</script> & </style>")
                .font(.custom("Geist", size: 14))
                .foregroundStyle(Color(red: 0.067, green: 0.067, blue: 0.067))
                .fixedSize()
                .offset(x: 16, y: 60)
            Text(verbatim: "Emoji 🚀✨ — ünïcödé ✓")
                .font(.custom("Geist", size: 14))
                .kerning(0.5)
                .multilineTextAlignment(.trailing)
                .foregroundStyle(Color(red: 0.067, green: 0.067, blue: 0.067))
                .fixedSize()
                .offset(x: 16, y: 104)
            // Line height 20 approximated with line spacing.
            Text(verbatim: "Line one\nLine two\n  indented")
                .font(.custom("Geist", size: 14))
                .lineSpacing(3.2)
                .foregroundStyle(Color(red: 0.067, green: 0.067, blue: 0.067))
                .frame(width: 320, height: 60, alignment: .topLeading)
                .offset(x: 16, y: 148)
            Text(verbatim: "Backslash \\ $dollar ${x} {braces} */ -- end")
                .font(.custom("Geist", size: 14))
                .foregroundStyle(Color(red: 0.067, green: 0.067, blue: 0.067))
                .fixedSize()
                .offset(x: 16, y: 192)
        }
        .frame(width: 360, height: 260, alignment: .topLeading)
        .background(Color.white)
    }
}

#Preview {
    EdgeCasesView()
}
