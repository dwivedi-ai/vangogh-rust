import SwiftUI

struct ShapesView: View {
    var body: some View {
        // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
        ZStack(alignment: .topLeading) {
            StarShape()
                .fill(Color(red: 0.961, green: 0.651, blue: 0.137))
                .frame(width: 48, height: 48)
                .offset(x: 16, y: 16)
            TriangleShape()
                .fill(EllipticalGradient(stops: [.init(color: Color.white, location: 0), .init(color: Color(red: 0.176, green: 0.616, blue: 0.471), location: 1)], center: .center, startRadiusFraction: 0, endRadiusFraction: 0.5))
                .overlay {
                    TriangleShape().stroke(Color(red: 0.118, green: 0.42, blue: 0.322), style: StrokeStyle(lineWidth: 2, lineJoin: .round))
                }
                .frame(width: 48, height: 40)
                .offset(x: 80, y: 16)
            DividerShape().stroke(Color(red: 0.78, green: 0.78, blue: 0.8), style: StrokeStyle(lineWidth: 1, dash: [4, 2]))
                .frame(width: 368, height: 0)
                .offset(x: 16, y: 90)
            IconShape()
                .fill(Color(red: 0.482, green: 0.38, blue: 1), style: FillStyle(eoFill: true))
                .frame(width: 32, height: 20)
                .offset(x: 150, y: 16)
            Rectangle()
                .fill(Color(red: 0.843, green: 0.216, blue: 0.247))
                .frame(width: 60, height: 30)
                .opacity(0.8)
                .blendMode(.multiply)
                .rotationEffect(.degrees(15), anchor: .topLeading)
                .offset(x: 220, y: 20)
            Rectangle()
                .fill(AngularGradient(stops: [.init(color: Color(red: 0.149, green: 0.502, blue: 0.922), location: 0), .init(color: Color(red: 0.961, green: 0.651, blue: 0.137), location: 0.5), .init(color: Color(red: 0.149, green: 0.502, blue: 0.922), location: 1)], center: .center, angle: .degrees(0)))
                .frame(width: 30, height: 40)
                .scaleEffect(x: -1, y: 1, anchor: .topLeading)
                .offset(x: 390, y: 16)
            Ellipse()
                .fill(Color(red: 0.322, green: 0.596, blue: 0.929))
                .overlay(Ellipse().fill(Color.white.opacity(0.4)))
                .frame(width: 80, height: 50)
                .blur(radius: 4)
                .offset(x: 16, y: 120)
            // Background blur approximated by a material.
            RoundedRectangle(cornerRadius: 20, style: .circular)
                .fill(Color.white.opacity(0.502))
                .overlay {
                    RoundedRectangle(cornerRadius: 21, style: .circular).stroke(Color.white, lineWidth: 2)
                        .padding(-1)
                }
                .frame(width: 120, height: 70)
                .overlay {
                    Around(shape: RoundedRectangle(cornerRadius: 20, style: .circular), margin: 2)
                        .fill(Color.white.opacity(0.5), style: FillStyle(eoFill: true))
                        .offset(x: 0, y: 1)
                        .clipShape(RoundedRectangle(cornerRadius: 20, style: .circular))
                }
                .background(.ultraThinMaterial)
                .offset(x: 110, y: 110)
            UnionShape()
                .fill(Color(red: 0.176, green: 0.616, blue: 0.471))
                .frame(width: 70, height: 50)
                .offset(x: 250, y: 110)
            // Boolean subtract exported with the even-odd rule: exact when the subtracted shapes lie inside the first one and do not overlap each other.
            RingShape()
                .fill(Color(red: 0.078, green: 0.451, blue: 0.902), style: FillStyle(eoFill: true))
                .frame(width: 50, height: 50)
                .offset(x: 330, y: 110)
            // Image asset: add the download's Assets/abababababababababababababababababababababababababababababababab to your asset catalog as "abababababababababababababababababababababababababababababababab".
            Image("abababababababababababababababababababababababababababababababab")
                .resizable()
                .scaledToFill()
                .frame(width: 96, height: 54)
                .clipShape(RoundedRectangle(cornerRadius: 8, style: .circular))
                .offset(x: 16, y: 230)
            ZStack(alignment: .topLeading) {
                Rectangle()
                    .fill(Color(red: 0.067, green: 0.067, blue: 0.067))
                    .frame(width: 10, height: 10)
                Rectangle()
                    .fill(Color(red: 0.067, green: 0.067, blue: 0.067))
                    .frame(width: 10, height: 10)
                    .offset(x: 20, y: 0)
            }
            .frame(width: 50, height: 10, alignment: .topLeading)
            .offset(x: 16, y: 200)
        }
        .frame(width: 400, height: 300, alignment: .topLeading)
        .background(Color.white)
    }
}

private struct StarShape: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: 24, y: 0))
        path.addLine(to: CGPoint(x: 31.42, y: 15.8))
        path.addLine(to: CGPoint(x: 48, y: 18.33))
        path.addLine(to: CGPoint(x: 36, y: 30.63))
        path.addLine(to: CGPoint(x: 38.83, y: 48))
        path.addLine(to: CGPoint(x: 24, y: 39.8))
        path.addLine(to: CGPoint(x: 9.17, y: 48))
        path.addLine(to: CGPoint(x: 12, y: 30.63))
        path.addLine(to: CGPoint(x: 0, y: 18.33))
        path.addLine(to: CGPoint(x: 16.58, y: 15.8))
        path.closeSubpath()
        return path.applying(
            CGAffineTransform(translationX: rect.minX, y: rect.minY).scaledBy(x: rect.width / 48, y: rect.height / 48)
        )
    }
}

private struct TriangleShape: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: 24, y: 0))
        path.addLine(to: CGPoint(x: 48, y: 40))
        path.addLine(to: CGPoint(x: 0, y: 40))
        path.closeSubpath()
        return path.applying(
            CGAffineTransform(translationX: rect.minX, y: rect.minY).scaledBy(x: rect.width / 48, y: rect.height / 40)
        )
    }
}

private struct DividerShape: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: 0, y: 0))
        path.addLine(to: CGPoint(x: 368, y: 0))
        return path.applying(
            CGAffineTransform(translationX: rect.minX, y: rect.minY).scaledBy(x: rect.width / 368, y: 1)
        )
    }
}

private struct IconShape: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: 0, y: 0))
        path.addLine(to: CGPoint(x: 26.23, y: 0))
        path.addCurve(to: CGPoint(x: 26.23, y: 20), control1: CGPoint(x: 32.79, y: 0), control2: CGPoint(x: 34.98, y: 10))
        path.addLine(to: CGPoint(x: 0, y: 20))
        path.closeSubpath()
        path.move(to: CGPoint(x: 6.56, y: 6))
        path.addLine(to: CGPoint(x: 13.12, y: 6))
        path.addLine(to: CGPoint(x: 13.12, y: 12))
        path.addLine(to: CGPoint(x: 6.56, y: 12))
        path.closeSubpath()
        return path.applying(
            CGAffineTransform(translationX: rect.minX, y: rect.minY).scaledBy(x: rect.width / 32, y: rect.height / 20)
        )
    }
}

private struct UnionShape: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: 0, y: 0))
        path.addLine(to: CGPoint(x: 50, y: 0))
        path.addLine(to: CGPoint(x: 50, y: 50))
        path.addLine(to: CGPoint(x: 0, y: 50))
        path.closeSubpath()
        path.move(to: CGPoint(x: 50, y: 10))
        path.addCurve(to: CGPoint(x: 70, y: 30), control1: CGPoint(x: 61.05, y: 10), control2: CGPoint(x: 70, y: 18.95))
        path.addCurve(to: CGPoint(x: 50, y: 50), control1: CGPoint(x: 70, y: 41.05), control2: CGPoint(x: 61.05, y: 50))
        path.addCurve(to: CGPoint(x: 30, y: 30), control1: CGPoint(x: 38.95, y: 50), control2: CGPoint(x: 30, y: 41.05))
        path.addCurve(to: CGPoint(x: 50, y: 10), control1: CGPoint(x: 30, y: 18.95), control2: CGPoint(x: 38.95, y: 10))
        path.closeSubpath()
        return path.applying(
            CGAffineTransform(translationX: rect.minX, y: rect.minY).scaledBy(x: rect.width / 70, y: rect.height / 50)
        )
    }
}

private struct RingShape: Shape {
    func path(in rect: CGRect) -> Path {
        var path = Path()
        path.move(to: CGPoint(x: 25, y: 0))
        path.addCurve(to: CGPoint(x: 50, y: 25), control1: CGPoint(x: 38.81, y: 0), control2: CGPoint(x: 50, y: 11.19))
        path.addCurve(to: CGPoint(x: 25, y: 50), control1: CGPoint(x: 50, y: 38.81), control2: CGPoint(x: 38.81, y: 50))
        path.addCurve(to: CGPoint(x: 0, y: 25), control1: CGPoint(x: 11.19, y: 50), control2: CGPoint(x: 0, y: 38.81))
        path.addCurve(to: CGPoint(x: 25, y: 0), control1: CGPoint(x: 0, y: 11.19), control2: CGPoint(x: 11.19, y: 0))
        path.closeSubpath()
        path.move(to: CGPoint(x: 25, y: 15))
        path.addCurve(to: CGPoint(x: 35, y: 25), control1: CGPoint(x: 30.52, y: 15), control2: CGPoint(x: 35, y: 19.48))
        path.addCurve(to: CGPoint(x: 25, y: 35), control1: CGPoint(x: 35, y: 30.52), control2: CGPoint(x: 30.52, y: 35))
        path.addCurve(to: CGPoint(x: 15, y: 25), control1: CGPoint(x: 19.48, y: 35), control2: CGPoint(x: 15, y: 30.52))
        path.addCurve(to: CGPoint(x: 25, y: 15), control1: CGPoint(x: 15, y: 19.48), control2: CGPoint(x: 19.48, y: 15))
        path.closeSubpath()
        return path.applying(
            CGAffineTransform(translationX: rect.minX, y: rect.minY).scaledBy(x: rect.width / 50, y: rect.height / 50)
        )
    }
}

/// Everything around a shape, out to `margin` past its frame (fill it with the even-odd rule):
/// an outside stroke's mask, an inner shadow's source.
private struct Around<S: Shape>: Shape {
    var shape: S
    var margin: CGFloat

    func path(in rect: CGRect) -> Path {
        var p = Path(rect.insetBy(dx: -margin, dy: -margin))
        p.addPath(shape.path(in: rect))
        return p
    }
}

#Preview {
    ShapesView()
}
