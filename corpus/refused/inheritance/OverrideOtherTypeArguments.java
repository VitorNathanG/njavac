import java.util.List;

class OverrideOtherTypeArguments {
    void take(List<String> values) {
    }

    static class Below extends OverrideOtherTypeArguments {
        void take(List<Integer> values) { // error: NJS0001
        }
    }
}
