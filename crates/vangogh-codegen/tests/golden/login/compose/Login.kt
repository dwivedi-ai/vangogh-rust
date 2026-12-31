import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
fun Login(modifier: Modifier = Modifier) {
    // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
    Box(
        modifier = modifier
            .size(393.dp, 852.dp)
            .clipToBounds()
            .background(Color.White),
    ) {
        Text(
            text = "Welcome back",
            modifier = Modifier.offset(x = 24.dp, y = 96.dp),
            color = Color(0xFF111111),
            fontSize = 28.sp,
            fontWeight = FontWeight.SemiBold,
            fontFamily = FontFamily.Default /* Geist */,
            lineHeight = 34.sp,
            softWrap = false,
            style = TextStyle(lineHeightStyle = HalfLeading),
        )
        Text(
            text = "Sign in to continue to vanGogh",
            modifier = Modifier.offset(x = 24.dp, y = 138.dp),
            color = Color(0xFF6B6B6B),
            fontSize = 16.sp,
            fontFamily = FontFamily.Default /* Geist */,
            lineHeight = 19.sp,
            softWrap = false,
            style = TextStyle(lineHeightStyle = HalfLeading),
        )
        // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
        Box(
            modifier = Modifier
                .offset(x = 24.dp, y = 190.dp)
                .size(345.dp, 48.dp)
                .background(Color(0xFFF5F5F7), RoundedCornerShape(10.dp))
                .border(1.dp, Color(0xFFE0E0E5), RoundedCornerShape(10.dp)),
        ) {
            Text(
                text = "you@example.com",
                modifier = Modifier.offset(x = 16.dp, y = 14.dp),
                color = Color(0xFF9A9AA0),
                fontSize = 16.sp,
                fontFamily = FontFamily.Default /* Geist */,
                lineHeight = 19.sp,
                softWrap = false,
                style = TextStyle(lineHeightStyle = HalfLeading),
            )
        }
        // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
        Box(
            modifier = Modifier
                .offset(x = 24.dp, y = 254.dp)
                .size(345.dp, 48.dp)
                .background(Color(0xFFF5F5F7), RoundedCornerShape(10.dp))
                .border(1.dp, Color(0xFFE0E0E5), RoundedCornerShape(10.dp)),
        ) {
            Text(
                text = "Password",
                modifier = Modifier.offset(x = 16.dp, y = 14.dp),
                color = Color(0xFF9A9AA0),
                fontSize = 16.sp,
                fontFamily = FontFamily.Default /* Geist */,
                lineHeight = 19.sp,
                softWrap = false,
                style = TextStyle(lineHeightStyle = HalfLeading),
            )
        }
        // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
        Box(
            modifier = Modifier
                .offset(x = 24.dp, y = 334.dp)
                .size(345.dp, 48.dp)
                .background(Color(0xFF1473E6), RoundedCornerShape(12.dp)),
        ) {
            Text(
                text = "Sign in",
                modifier = Modifier.offset(x = 145.dp, y = 14.dp),
                color = Color.White,
                fontSize = 16.sp,
                fontWeight = FontWeight.SemiBold,
                fontFamily = FontFamily.Default /* Geist */,
                lineHeight = 19.sp,
                textAlign = TextAlign.Center,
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
private fun LoginPreview() {
    Login()
}
