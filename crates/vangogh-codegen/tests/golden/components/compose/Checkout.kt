import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
fun Checkout(modifier: Modifier = Modifier) {
    Column(
        modifier = modifier
            .size(390.dp, 300.dp)
            .clipToBounds()
            .background(Color.White)
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(8.dp))
                .background(Color(0xFF2563EB), RoundedCornerShape(8.dp))
                .padding(horizontal = 16.dp, vertical = 12.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(16.dp, 16.dp)
                    .background(Color.White),
            )
            Text(
                text = "Pay now",
                color = Color.White,
                fontSize = 16.sp,
                fontFamily = FontFamily.Default /* Geist */,
                lineHeight = 19.sp,
                softWrap = false,
                style = TextStyle(lineHeightStyle = HalfLeading),
            )
        }
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(8.dp))
                .background(Color(0xFFE5E7EB), RoundedCornerShape(8.dp))
                .padding(horizontal = 16.dp, vertical = 12.dp),
        ) {
            Text(
                text = "Cancel",
                color = Color(0xFF111827),
                fontSize = 16.sp,
                fontFamily = FontFamily.Default /* Geist */,
                lineHeight = 19.sp,
                softWrap = false,
                style = TextStyle(lineHeightStyle = HalfLeading),
            )
        }
        Box(
            modifier = Modifier
                .clip(RoundedCornerShape(8.dp))
                .background(Color(0xFFDC2626), RoundedCornerShape(8.dp))
                .padding(horizontal = 16.dp, vertical = 12.dp),
        ) {
            Text(
                text = "Button",
                color = Color.White,
                fontSize = 16.sp,
                fontFamily = FontFamily.Default /* Geist */,
                lineHeight = 19.sp,
                softWrap = false,
                style = TextStyle(lineHeightStyle = HalfLeading),
            )
        }
    }
}

/** vanGogh's line box: each line's leading split evenly above and below it (CSS half-leading). */
private val HalfLeading = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None)

@Preview
@Composable
private fun CheckoutPreview() {
    Checkout()
}
