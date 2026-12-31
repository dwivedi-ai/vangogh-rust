import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.IntrinsicSize
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp

@Composable
fun Gallery(modifier: Modifier = Modifier) {
    // Spanning cells ignore the gaps they cross.
    Column(
        modifier = modifier
            .width(360.dp)
            .background(Color.White)
            .padding(16.dp),
        verticalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Box(modifier = Modifier.weight(2f)) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(50.dp)
                        .background(Color(0xFFDDE6F7), RoundedCornerShape(6.dp)),
                )
            }
            Box(modifier = Modifier.width(80.dp)) {
                Box(
                    modifier = Modifier
                        .size(60.dp, 60.dp)
                        .background(Color(0xFFDDE6F7), RoundedCornerShape(6.dp)),
                )
            }
        }
        Row(
            modifier = Modifier.height(IntrinsicSize.Max),
            horizontalArrangement = Arrangement.spacedBy(12.dp),
        ) {
            Box(modifier = Modifier.weight(1f)) {
                Box(
                    modifier = Modifier
                        .size(60.dp, 70.dp)
                        .background(Color(0xFFDDE6F7), RoundedCornerShape(6.dp)),
                )
            }
            Box(modifier = Modifier.weight(1f)) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .fillMaxHeight()
                        .background(Color(0xFFDDE6F7), RoundedCornerShape(6.dp)),
                )
            }
            Box(modifier = Modifier.width(80.dp)) {
                Box(
                    modifier = Modifier
                        .size(60.dp, 70.dp)
                        .background(Color(0xFFDDE6F7), RoundedCornerShape(6.dp)),
                )
            }
        }
        Row(horizontalArrangement = Arrangement.spacedBy(12.dp)) {
            Spacer(modifier = Modifier.weight(1f))
            Spacer(modifier = Modifier.weight(1f))
            Box(
                modifier = Modifier.width(80.dp),
                contentAlignment = Alignment.BottomCenter,
            ) {
                Box(
                    modifier = Modifier
                        .size(60.dp, 50.dp)
                        .background(Color(0xFFDDE6F7), RoundedCornerShape(6.dp)),
                )
            }
        }
    }
}

@Preview
@Composable
private fun GalleryPreview() {
    Gallery()
}
