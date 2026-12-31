import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.LineHeightStyle
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

@OptIn(ExperimentalLayoutApi::class)
@Composable
fun Dashboard(modifier: Modifier = Modifier) {
    Column(
        modifier = modifier
            .size(393.dp, 600.dp)
            .background(Color(0xFFF7F7F8))
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(12.dp),
    ) {
        Row(
            modifier = Modifier
                .fillMaxWidth()
                .height(40.dp),
            horizontalArrangement = Arrangement.SpaceBetween,
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Box(
                modifier = Modifier
                    .size(32.dp, 32.dp)
                    .background(Color(0xFF1473E6)),
            )
            Text(
                text = "Overview",
                color = Color(0xFF111111),
                fontSize = 18.sp,
                fontWeight = FontWeight.SemiBold,
                fontFamily = FontFamily.Default /* Geist */,
                lineHeight = 22.sp,
                softWrap = false,
                style = TextStyle(lineHeightStyle = HalfLeading),
            )
            Box(
                modifier = Modifier
                    .size(32.dp, 32.dp)
                    .background(Color(0xFFF5A623), CircleShape),
            )
        }
        Box(
            modifier = Modifier
                .fillMaxWidth()
                .height(IntrinsicSize.Max),
        ) {
            // The flow; absolute children follow in the enclosing Box.
            Row(
                modifier = Modifier.fillMaxWidth(),
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .height(80.dp)
                        .background(Color.White, RoundedCornerShape(12.dp)),
                )
                Box(
                    modifier = Modifier
                        .weight(1f)
                        .height(80.dp)
                        .background(Color(0xFFEEF4FF), RoundedCornerShape(12.dp)),
                )
                Box(
                    modifier = Modifier
                        .width(100.dp)
                        .fillMaxHeight()
                        .background(Color.White, RoundedCornerShape(12.dp)),
                )
            }
            // Constraints are not exported to Compose; positioned from the top-left.
            Box(
                modifier = Modifier
                    .offset(x = 345.dp, y = -6.dp)
                    .size(12.dp, 12.dp)
                    .background(Color(0xFFD7373F), CircleShape),
            )
        }
        FlowRow(
            modifier = Modifier.fillMaxWidth(),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
            verticalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(
                modifier = Modifier
                    .size(90.dp, 28.dp)
                    .background(Color(0xFFE8E8ED), RoundedCornerShape(14.dp)),
            )
            Box(
                modifier = Modifier
                    .size(120.dp, 28.dp)
                    .background(Color(0xFFE8E8ED), RoundedCornerShape(14.dp)),
            )
            Box(
                modifier = Modifier
                    .size(70.dp, 28.dp)
                    .background(Color(0xFFE8E8ED), RoundedCornerShape(14.dp)),
            )
            Box(
                modifier = Modifier
                    .size(110.dp, 28.dp)
                    .background(Color(0xFFE8E8ED), RoundedCornerShape(14.dp)),
            )
            Box(
                modifier = Modifier
                    .size(100.dp, 28.dp)
                    .background(Color(0xFFE8E8ED), RoundedCornerShape(14.dp)),
            )
        }
        Column(
            modifier = Modifier
                .weight(1f)
                .fillMaxWidth()
                .widthIn(max = 400.dp)
                .background(Color.White)
                .padding(horizontal = 16.dp, vertical = 12.dp),
            verticalArrangement = Arrangement.spacedBy(4.dp, Alignment.Bottom),
            horizontalAlignment = Alignment.CenterHorizontally,
        ) {
            Text(
                text = "Last sync",
                color = Color(0xFF6B6B6B),
                fontSize = 13.sp,
                fontFamily = FontFamily.Default /* Geist */,
                lineHeight = 16.sp,
                softWrap = false,
                style = TextStyle(lineHeightStyle = HalfLeading),
            )
            Text(
                text = "2 minutes ago",
                color = Color(0xFF111111),
                fontSize = 15.sp,
                fontWeight = FontWeight.Medium,
                fontFamily = FontFamily.Default /* Geist */,
                lineHeight = 18.sp,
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
private fun DashboardPreview() {
    Dashboard()
}
