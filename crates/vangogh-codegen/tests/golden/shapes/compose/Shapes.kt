import androidx.compose.foundation.Canvas
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.GenericShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.alpha
import androidx.compose.ui.draw.blur
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.drawWithContent
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Rect
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.BlendMode
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.CompositingStrategy
import androidx.compose.ui.graphics.Path
import androidx.compose.ui.graphics.PathEffect
import androidx.compose.ui.graphics.PathFillType
import androidx.compose.ui.graphics.Shader
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.StrokeJoin
import androidx.compose.ui.graphics.SweepGradientShader
import androidx.compose.ui.graphics.TransformOrigin
import androidx.compose.ui.graphics.drawscope.DrawScope
import androidx.compose.ui.graphics.drawscope.Stroke
import androidx.compose.ui.graphics.drawscope.scale
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.graphics.shadow.InnerShadowPainter
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.graphics.vector.PathParser
import androidx.compose.ui.layout.ContentScale
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp

private val GlassInnerShadow = InnerShadowPainter(RoundedCornerShape(20.dp), Shadow(radius = 0.dp, spread = 0.dp, color = Color(0x80FFFFFF), offset = DpOffset(0.dp, 1.dp)))

@Composable
fun Shapes(modifier: Modifier = Modifier) {
    // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
    Box(
        modifier = modifier
            .size(400.dp, 300.dp)
            .background(Color.White),
    ) {
        Canvas(
            modifier = Modifier
                .offset(x = 16.dp, y = 16.dp)
                .size(48.dp, 48.dp),
        ) {
            val fillPath = PathParser().parsePathString("M24 0 L31.416 15.801 L48 18.334 L36 30.633 L38.833 48 L24 39.801 L9.167 48 L12 30.633 L0 18.334 L16.584 15.801 Z").toPath()
            scale(size.width / 48f, size.height / 48f, pivot = Offset.Zero) {
                drawPath(fillPath, color = Color(0xFFF5A623))
            }
        }
        // Elliptical gradient approximated by a circle.
        Canvas(
            modifier = Modifier
                .offset(x = 80.dp, y = 16.dp)
                .size(48.dp, 40.dp),
        ) {
            val fillPath = PathParser().parsePathString("M24 0 L48 40 L0 40 Z").toPath()
            scale(size.width / 48f, size.height / 40f, pivot = Offset.Zero) {
                drawPath(fillPath, brush = Brush.radialGradient(0f to Color.White, 1f to Color(0xFF2D9D78), center = Offset(24f, 20f), radius = 24f))
                drawPath(fillPath, color = Color(0xFF1E6B52), style = Stroke(width = 2f, join = StrokeJoin.Round))
            }
        }
        Canvas(
            modifier = Modifier
                .offset(x = 16.dp, y = 90.dp)
                .size(368.dp, 0.dp),
        ) {
            val strokePath = PathParser().parsePathString("M0 0 L368 0").toPath()
            scale(size.width / 368f, density, pivot = Offset.Zero) {
                drawPath(strokePath, color = Color(0xFFC7C7CC), style = Stroke(width = 1f, pathEffect = PathEffect.dashPathEffect(floatArrayOf(4f, 2f))))
            }
        }
        Canvas(
            modifier = Modifier
                .offset(x = 150.dp, y = 16.dp)
                .size(32.dp, 20.dp),
        ) {
            val fillPath = PathParser().parsePathString("M0 0 L26.233 0 C32.791 0 34.977 10 26.233 20 L0 20 Z M6.558 6 L13.116 6 L13.116 12 L6.558 12 Z").toPath()
            fillPath.fillType = PathFillType.EvenOdd
            scale(size.width / 32f, size.height / 20f, pivot = Offset.Zero) {
                drawPath(fillPath, color = Color(0xFF7B61FF))
            }
        }
        Box(
            modifier = Modifier
                .offset(x = 220.dp, y = 20.dp)
                .graphicsLayer { rotationZ = 15f; transformOrigin = TransformOrigin(0f, 0f) }
                .graphicsLayer { blendMode = BlendMode.Multiply; compositingStrategy = CompositingStrategy.Offscreen }
                .alpha(0.8f)
                .size(60.dp, 30.dp)
                .background(Color(0xFFD7373F)),
        )
        Box(
            modifier = Modifier
                .offset(x = 390.dp, y = 16.dp)
                .graphicsLayer { scaleX = -1f; transformOrigin = TransformOrigin(0f, 0f) }
                .size(30.dp, 40.dp)
                .background(relativeSweepGradient(Offset(0.5f, 0.5f), 0f to Color(0xFF2680EB), 0.5f to Color(0xFFF5A623), 1f to Color(0xFF2680EB))),
        )
        Box(
            modifier = Modifier
                .offset(x = 16.dp, y = 120.dp)
                .size(80.dp, 50.dp)
                .blur(4.dp)
                .background(Color(0xFF5298ED), EllipseShape)
                .background(Color(0x66FFFFFF), EllipseShape),
        )
        // Background blur is not exported to Compose.
        Box(
            modifier = Modifier
                .offset(x = 110.dp, y = 110.dp)
                .size(120.dp, 70.dp)
                .drawWithContent {
                    drawContent()
                    with(GlassInnerShadow) { draw(size) }
                }
                .drawWithContent {
                    drawContent()
                    drawPath(
                        Path().apply {
                            fillType = PathFillType.EvenOdd
                            addPath(roundedOutline(radius = 22f, insets = floatArrayOf(-2f, -2f, -2f, -2f)))
                            addPath(roundedOutline(radius = 20f))
                        },
                        Color.White,
                    )
                }
                .background(Color(0x80FFFFFF), RoundedCornerShape(20.dp)),
        )
        Canvas(
            modifier = Modifier
                .offset(x = 250.dp, y = 110.dp)
                .size(70.dp, 50.dp),
        ) {
            val fillPath = PathParser().parsePathString("M0 0 L50 0 L50 50 L0 50 Z M50 10 C61.046 10 70 18.954 70 30 C70 41.046 61.046 50 50 50 C38.954 50 30 41.046 30 30 C30 18.954 38.954 10 50 10 Z").toPath()
            scale(size.width / 70f, size.height / 50f, pivot = Offset.Zero) {
                drawPath(fillPath, color = Color(0xFF2D9D78))
            }
        }
        // Boolean subtract exported with the even-odd rule: exact when the subtracted shapes lie inside the first one and do not overlap each other.
        Canvas(
            modifier = Modifier
                .offset(x = 330.dp, y = 110.dp)
                .size(50.dp, 50.dp),
        ) {
            val fillPath = PathParser().parsePathString("M25 0 C38.807 0 50 11.193 50 25 C50 38.807 38.807 50 25 50 C11.193 50 0 38.807 0 25 C0 11.193 11.193 0 25 0 Z M25 15 C30.523 15 35 19.477 35 25 C35 30.523 30.523 35 25 35 C19.477 35 15 30.523 15 25 C15 19.477 19.477 15 25 15 Z").toPath()
            fillPath.fillType = PathFillType.EvenOdd
            scale(size.width / 50f, size.height / 50f, pivot = Offset.Zero) {
                drawPath(fillPath, color = Color(0xFF1473E6))
            }
        }
        // Image asset: the download's res/drawable/image_abababababab goes in your app's res/drawable.
        Image(
            painter = painterResource(R.drawable.image_abababababab),
            modifier = Modifier
                .offset(x = 16.dp, y = 230.dp)
                .size(96.dp, 54.dp)
                .clip(RoundedCornerShape(8.dp)),
            contentDescription = "Team photo",
            contentScale = ContentScale.Crop,
        )
        Box(
            modifier = Modifier
                .offset(x = 16.dp, y = 200.dp)
                .size(50.dp, 10.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(10.dp, 10.dp)
                    .background(Color(0xFF111111)),
            )
            Box(
                modifier = Modifier
                    .offset(x = 20.dp, y = 0.dp)
                    .size(10.dp, 10.dp)
                    .background(Color(0xFF111111)),
            )
        }
    }
}

private val EllipseShape = GenericShape { size, _ -> addOval(Rect(Offset.Zero, size)) }

/**
 * A rounded rectangle [insets] (top, right, bottom, left; dp) in from the bounds, each corner with
 * its own horizontal and vertical radius ([radii]: top-left, top-right, bottom-right, bottom-left,
 * x then y; dp), drawn clockwise from the end of the top-left corner, where vanGogh starts dashes.
 */
private fun DrawScope.roundedOutline(radii: FloatArray, insets: FloatArray = FloatArray(4)): Path {
    val (t, r, b, l) = insets.map { it.dp.toPx() }
    val k = radii.map { it.dp.toPx() }
    val (x0, y0, x1, y1) = listOf(l, t, size.width - r, size.height - b)
    return Path().apply {
        moveTo(x0 + k[0], y0)
        lineTo(x1 - k[2], y0)
        if (k[2] > 0f) arcTo(Rect(x1 - 2 * k[2], y0, x1, y0 + 2 * k[3]), -90f, 90f, false)
        lineTo(x1, y1 - k[5])
        if (k[4] > 0f) arcTo(Rect(x1 - 2 * k[4], y1 - 2 * k[5], x1, y1), 0f, 90f, false)
        lineTo(x0 + k[6], y1)
        if (k[6] > 0f) arcTo(Rect(x0, y1 - 2 * k[7], x0 + 2 * k[6], y1), 90f, 90f, false)
        lineTo(x0, y0 + k[1])
        if (k[0] > 0f) arcTo(Rect(x0, y0, x0 + 2 * k[0], y0 + 2 * k[1]), 180f, 90f, false)
        close()
    }
}

/** [roundedOutline] with one circular [radius] (dp) at every corner. */
private fun DrawScope.roundedOutline(radius: Float, insets: FloatArray = FloatArray(4)): Path =
    roundedOutline(FloatArray(8) { radius }, insets)

private fun relativeSweepGradient(center: Offset, vararg stops: Pair<Float, Color>): Brush =
    object : ShaderBrush() {
        override fun createShader(size: Size): Shader = SweepGradientShader(
            center = Offset(center.x * size.width, center.y * size.height),
            colors = stops.map { it.second },
            colorStops = stops.map { it.first },
        )
    }

@Preview
@Composable
private fun ShapesPreview() {
    Shapes()
}
