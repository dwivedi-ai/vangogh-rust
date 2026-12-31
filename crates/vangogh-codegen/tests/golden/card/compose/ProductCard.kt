import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.geometry.Offset
import androidx.compose.ui.geometry.Size
import androidx.compose.ui.graphics.Brush
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.LinearGradientShader
import androidx.compose.ui.graphics.Shader
import androidx.compose.ui.graphics.ShaderBrush
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.heading
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.DpOffset
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
fun ProductCard(modifier: Modifier = Modifier) {
    Column(
        modifier = modifier
            .width(320.dp)
            .dropShadow(RoundedCornerShape(16.dp), Shadow(radius = 24.dp, spread = -4.dp, color = Color(0x1F000000), offset = DpOffset(0.dp, 8.dp)))
            .clip(RoundedCornerShape(16.dp))
            .background(Color.White, RoundedCornerShape(16.dp))
            .padding(24.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(160.dp)
                .background(relativeLinearGradient(Offset(0.146f, 0.146f), Offset(0.854f, 0.854f), 0f to Color(0xFF7B61FF), 1f to Color(0xFF1473E6)), RoundedCornerShape(12.dp)),
        )
        Text(
            text = "vanGogh Pro",
            modifier = Modifier
                .semantics { heading() }
                .fillMaxWidth(),
            color = Color(0xFF111111),
            fontSize = 24.sp,
            fontWeight = FontWeight.Bold,
            fontFamily = FontFamily.Default /* Geist */,
            lineHeight = 29.sp,
            style = TextStyle(lineHeightStyle = HalfLeading),
        )
        Text(
            text = "Design with an AI that edits through the same commands you do.",
            modifier = Modifier.fillMaxWidth(),
            color = Color(0xFF555555),
            fontSize = 14.sp,
            fontFamily = FontFamily.Default /* Geist */,
            lineHeight = 20.sp,
            style = TextStyle(lineHeightStyle = HalfLeading),
        )
        Row(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text(
                text = "\$12/mo",
                color = Color(0xFF111111),
                fontSize = 20.sp,
                fontWeight = FontWeight.SemiBold,
                fontFamily = FontFamily.Default /* Geist */,
                lineHeight = 24.sp,
                softWrap = false,
                style = TextStyle(lineHeightStyle = HalfLeading),
            )
            Row(
                modifier = Modifier
                    .weight(1f)
                    .clickable(role = Role.Button) {}
                    .background(Color(0xFF1473E6), RoundedCornerShape(8.dp))
                    .padding(horizontal = 20.dp, vertical = 12.dp),
                horizontalArrangement = Arrangement.Center,
                verticalAlignment = Alignment.CenterVertically,
            ) {
                Text(
                    text = "Get started",
                    color = Color.White,
                    fontSize = 15.sp,
                    fontWeight = FontWeight.SemiBold,
                    fontFamily = FontFamily.Default /* Geist */,
                    lineHeight = 18.sp,
                    softWrap = false,
                    style = TextStyle(lineHeightStyle = HalfLeading),
                )
            }
        }
    }
}

/** vanGogh's line box: each line's leading split evenly above and below it (CSS half-leading). */
private val HalfLeading = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None)

private fun relativeLinearGradient(start: Offset, end: Offset, vararg stops: Pair<Float, Color>): Brush =
    object : ShaderBrush() {
        override fun createShader(size: Size): Shader = LinearGradientShader(
            from = Offset(start.x * size.width, start.y * size.height),
            to = Offset(end.x * size.width, end.y * size.height),
            colors = stops.map { it.second },
            colorStops = stops.map { it.first },
        )
    }

@Preview
@Composable
private fun ProductCardPreview() {
    ProductCard()
}
