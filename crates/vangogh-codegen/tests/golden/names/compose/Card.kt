import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clipToBounds
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.dialog
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.role
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@Composable
fun Card(modifier: Modifier = Modifier) {
    Column(
        modifier = modifier
            .size(390.dp, 400.dp)
            .clipToBounds()
            .background(Color.White)
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(16.dp),
    ) {
        Box(
            modifier = Modifier
                .clipToBounds()
                .background(Color.White)
                .padding(8.dp),
        ) {
            Text(
                text = "Wi-Fi",
                color = Color(0xFF111111),
                fontSize = 16.sp,
                fontFamily = FontFamily.Default /* Geist */,
                lineHeight = 19.sp,
                softWrap = false,
                style = TextStyle(lineHeightStyle = HalfLeading),
            )
            Box(
                modifier = Modifier
                    .size(32.dp, 20.dp)
                    .background(Color(0xFF34C759)),
            )
        }
        Card(
            modifier = Modifier
                .size(160.dp, 40.dp)
                .clipToBounds(),
        )
        Icon(
            modifier = Modifier
                .size(160.dp, 40.dp)
                .clipToBounds(),
        )
        Box(
            modifier = Modifier
                .size(160.dp, 40.dp)
                .clipToBounds()
                .background(Color(0xFF2563EB)),
        )
        Row(
            modifier = Modifier
                .size(358.dp, 40.dp)
                .clipToBounds(),
            horizontalArrangement = Arrangement.spacedBy(4.dp),
        ) {
            Box(
                modifier = Modifier
                    .semantics(mergeDescendants = true) { role = Role.Switch; contentDescription = "A switch" }
                    .size(40.dp, 20.dp)
                    .background(Color(0xFFE5E7EB)),
            )
            Box(
                modifier = Modifier
                    .semantics(mergeDescendants = true) { role = Role.Checkbox; contentDescription = "A checkbox" }
                    .size(40.dp, 20.dp)
                    .background(Color(0xFFE5E7EB)),
            )
            Box(
                modifier = Modifier
                    .semantics(mergeDescendants = true) { role = Role.RadioButton; contentDescription = "A radio" }
                    .size(40.dp, 20.dp)
                    .background(Color(0xFFE5E7EB)),
            )
            Box(
                modifier = Modifier
                    .semantics(mergeDescendants = true) { role = Role.Tab; contentDescription = "A tab" }
                    .size(40.dp, 20.dp)
                    .background(Color(0xFFE5E7EB)),
            )
            Box(
                modifier = Modifier
                    .semantics(mergeDescendants = true) { role = Role.Button; contentDescription = "A menuItem" }
                    .size(40.dp, 20.dp)
                    .background(Color(0xFFE5E7EB)),
            )
            Box(
                modifier = Modifier
                    .semantics(mergeDescendants = true) { progressBarRangeInfo = ProgressBarRangeInfo(0f, 0f..1f); contentDescription = "A slider" }
                    .size(40.dp, 20.dp)
                    .background(Color(0xFFE5E7EB)),
            )
            Box(
                modifier = Modifier
                    .semantics { dialog(); contentDescription = "A dialog" }
                    .size(40.dp, 20.dp)
                    .background(Color(0xFFE5E7EB)),
            )
            Box(
                modifier = Modifier
                    .clearAndSetSemantics {}
                    .size(40.dp, 20.dp)
                    .background(Color(0xFFE5E7EB)),
            )
        }
    }
}

/** vanGogh's line box: each line's leading split evenly above and below it (CSS half-leading). */
private val HalfLeading = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None)

@Preview
@Composable
private fun CardPreview() {
    Card()
}
