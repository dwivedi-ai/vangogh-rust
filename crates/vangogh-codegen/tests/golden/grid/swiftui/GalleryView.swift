import SwiftUI

struct GalleryView: View {
    var body: some View {
        Grid(alignment: .topLeading, horizontalSpacing: 12, verticalSpacing: 8) {
            GridRow {
                RoundedRectangle(cornerRadius: 6, style: .circular)
                    .fill(Color(red: 0.867, green: 0.902, blue: 0.969))
                    .frame(maxWidth: .infinity, minHeight: 50, maxHeight: 50)
                    .frame(maxWidth: .infinity, alignment: .topLeading)
                    .gridCellColumns(2)
                RoundedRectangle(cornerRadius: 6, style: .circular)
                    .fill(Color(red: 0.867, green: 0.902, blue: 0.969))
                    .frame(width: 60, height: 60)
                    .frame(width: 80, alignment: .topLeading)
            }
            GridRow {
                RoundedRectangle(cornerRadius: 6, style: .circular)
                    .fill(Color(red: 0.867, green: 0.902, blue: 0.969))
                    .frame(width: 60, height: 70)
                    .frame(maxWidth: .infinity, alignment: .topLeading)
                RoundedRectangle(cornerRadius: 6, style: .circular)
                    .fill(Color(red: 0.867, green: 0.902, blue: 0.969))
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .frame(maxWidth: .infinity, alignment: .topLeading)
                RoundedRectangle(cornerRadius: 6, style: .circular)
                    .fill(Color(red: 0.867, green: 0.902, blue: 0.969))
                    .frame(width: 60, height: 70)
                    .frame(width: 80, alignment: .topLeading)
            }
            GridRow {
                Color.clear
                    .gridCellUnsizedAxes([.horizontal, .vertical])
                Color.clear
                    .gridCellUnsizedAxes([.horizontal, .vertical])
                RoundedRectangle(cornerRadius: 6, style: .circular)
                    .fill(Color(red: 0.867, green: 0.902, blue: 0.969))
                    .frame(width: 60, height: 50)
                    .frame(width: 80, alignment: .topLeading)
                    .gridCellAnchor(UnitPoint(x: 0.5, y: 1))
            }
        }
        .padding(16)
        .frame(width: 360, alignment: .topLeading)
        .background(Color.white)
    }
}

#Preview {
    GalleryView()
}
