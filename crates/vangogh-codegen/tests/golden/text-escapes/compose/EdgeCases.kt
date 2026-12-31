import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
fun EdgeCases(modifier: Modifier = Modifier) {
    // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
    Box(
        modifier = modifier
            .size(360.dp, 260.dp)
            .background(Color.White),
    ) {
        Text(
            text = "Quotes \"double\" & 'single'",
            modifier = Modifier
                .offset(x = 16.dp, y = 16.dp)
                .semantics { contentDescription = "A \"quoted\" label & more" },
            color = Color(0xFF111111),
            fontSize = 14.sp,
            fontFamily = FontFamily.Default /* Geist */,
            lineHeight = 17.sp,
            softWrap = false,
            style = TextStyle(lineHeightStyle = HalfLeading),
        )
        Text(
            text = "<script>alert('x')</script> & </style>",
            modifier = Modifier.offset(x = 16.dp, y = 60.dp),
            color = Color(0xFF111111),
            fontSize = 14.sp,
            fontFamily = FontFamily.Default /* Geist */,
            lineHeight = 17.sp,
            softWrap = false,
            style = TextStyle(lineHeightStyle = HalfLeading),
        )
        Text(
            text = "Emoji 🚀✨ — ünïcödé ✓",
            modifier = Modifier.offset(x = 16.dp, y = 104.dp),
            color = Color(0xFF111111),
            fontSize = 14.sp,
            fontFamily = FontFamily.Default /* Geist */,
            letterSpacing = 0.5.sp,
            lineHeight = 17.sp,
            textAlign = TextAlign.End,
            softWrap = false,
            style = TextStyle(lineHeightStyle = HalfLeading),
        )
        Text(
            text = "Line one\nLine two\n  indented",
            modifier = Modifier
                .offset(x = 16.dp, y = 148.dp)
                .size(320.dp, 60.dp),
            color = Color(0xFF111111),
            fontSize = 14.sp,
            fontFamily = FontFamily.Default /* Geist */,
            lineHeight = 20.sp,
            style = TextStyle(lineHeightStyle = HalfLeading),
        )
        Text(
            text = "Backslash \\ \$dollar \${x} {braces} */ -- end",
            modifier = Modifier.offset(x = 16.dp, y = 192.dp),
            color = Color(0xFF111111),
            fontSize = 14.sp,
            fontFamily = FontFamily.Default /* Geist */,
            lineHeight = 17.sp,
            softWrap = false,
            style = TextStyle(lineHeightStyle = HalfLeading),
        )
    }
}

/** vanGogh's line box: each line's leading split evenly above and below it (CSS half-leading). */
private val HalfLeading = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None)

@Preview
@Composable
private fun EdgeCasesPreview() {
    EdgeCases()
}
