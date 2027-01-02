import java.util.ArrayList;
import java.util.List;

class ResultOfOtherTypeArguments {
    List<String> give() {
        return null;
    }

    static class Below extends ResultOfOtherTypeArguments {
        ArrayList<Integer> give() { // error: NJS0001
            return null;
        }
    }
}
