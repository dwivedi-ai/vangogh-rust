import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.dropShadow
import androidx.compose.ui.graphics.shadow.Shadow
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.semantics.contentDescription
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
fun SettingsPanel(modifier: Modifier = Modifier) {
    Column(
        modifier = modifier
            .width(320.dp)
            .background(VanGoghTheme.colors.colorBgSurface, RoundedCornerShape(12.dp /* radius/lg */))
            .padding(16.dp /* space/lg */),
        verticalArrangement = Arrangement.spacedBy(12.dp /* space/md */),
    ) {
        Text(
            text = "Notifications",
            color = VanGoghTheme.colors.colorTextPrimary,
            fontSize = 17.sp /* font/size/title */,
            fontWeight = FontWeight.SemiBold,
            fontFamily = FontFamily.Default /* Geist */,
            lineHeight = 20.sp,
            softWrap = false,
            style = TextStyle(lineHeightStyle = HalfLeading),
        )
        Box(
            modifier = Modifier
                .clickable(role = Role.Button) {}
                .semantics { contentDescription = "Save settings" }
                .fillMaxWidth()
                .height(44.dp)
                .dropShadow(RoundedCornerShape(8.dp /* radius/md */), Shadow(radius = 6.dp, spread = 0.dp, color = VanGoghTheme.colors.shadowFocus, offset = DpOffset(0.dp, 2.dp)))
                .background(VanGoghTheme.colors.colorActionPrimary, RoundedCornerShape(8.dp /* radius/md */))
                .border(1.dp, VanGoghTheme.colors.colorActionPrimaryPressed, RoundedCornerShape(8.dp /* radius/md */)),
        )
        Switch(
            modifier = Modifier.size(52.dp, 32.dp),
            checked = true,
            label = "Email alerts",
            size = "md",
        )
    }
}

/** vanGogh's line box: each line's leading split evenly above and below it (CSS half-leading). */
private val HalfLeading = LineHeightStyle(LineHeightStyle.Alignment.Center, LineHeightStyle.Trim.None)

@Preview
@Composable
private fun SettingsPanelPreview() {
    SettingsPanel()
}
