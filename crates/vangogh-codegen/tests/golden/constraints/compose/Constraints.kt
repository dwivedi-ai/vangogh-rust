import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.offset
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.tooling.preview.Preview
import androidx.compose.ui.unit.dp

@Composable
fun Constraints(modifier: Modifier = Modifier) {
    // Absolute layout: add auto layout to this frame in vanGogh for responsive code.
    Box(
        modifier = modifier
            .size(300.dp, 200.dp)
            .background(Color.White),
    ) {
        Box(
            modifier = Modifier
                .offset(x = 10.dp, y = 10.dp)
                .size(40.dp, 20.dp)
                .background(Color(0xFF1473E6)),
        )
        // Constraints are not exported to Compose; positioned from the top-left.
        Box(
            modifier = Modifier
                .offset(x = 240.dp, y = 170.dp)
                .size(50.dp, 20.dp)
                .background(Color(0xFF1473E6)),
        )
        // Constraints are not exported to Compose; positioned from the top-left.
        Box(
            modifier = Modifier
                .offset(x = 130.dp, y = 90.dp)
                .size(40.dp, 20.dp)
                .background(Color(0xFF1473E6)),
        )
        // Constraints are not exported to Compose; positioned from the top-left.
        Box(
            modifier = Modifier
                .offset(x = 20.dp, y = 140.dp)
                .size(260.dp, 10.dp)
                .background(Color(0xFF1473E6)),
        )
        // Constraints are not exported to Compose; positioned from the top-left.
        Box(
            modifier = Modifier
                .offset(x = 60.dp, y = 40.dp)
                .size(60.dp, 30.dp)
                .background(Color(0xFF1473E6)),
        )
        // Constraints are not exported to Compose; positioned from the top-left.
        Box(
            modifier = Modifier
                .offset(x = 0.dp, y = 190.dp)
                .size(300.dp, 10.dp)
                .background(Color(0xFF1473E6)),
        )
        Box(
            modifier = Modifier
                .offset(x = 160.dp, y = 10.dp)
                .width(120.dp)
                .background(Color(0xFFF5F5F7))
                .border(4.dp, Color(0xFFD7373F)),
        ) {
            // The flow; absolute children follow in the enclosing Box.
            Column(
                modifier = Modifier
                    .fillMaxWidth()
                    .padding(10.dp),
                verticalArrangement = Arrangement.spacedBy(4.dp),
            ) {
                Box(
                    modifier = Modifier
                        .fillMaxWidth()
                        .height(12.dp)
                        .background(Color(0xFF2D9D78)),
                )
                Box(
                    modifier = Modifier
                        .size(30.dp, 12.dp)
                        .background(Color(0xFF2D9D78)),
                )
            }
            // Constraints are not exported to Compose; positioned from the top-left.
            Box(
                modifier = Modifier
                    .offset(x = 100.dp, y = 2.dp)
                    .size(10.dp, 10.dp)
                    .background(Color(0xFFF5A623), CircleShape),
            )
        }
    }
}

@Preview
@Composable
private fun ConstraintsPreview() {
    Constraints()
}
