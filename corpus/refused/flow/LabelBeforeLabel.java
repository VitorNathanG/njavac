public class LabelBeforeLabel {
    public static void main(String[] args) {
        first:
        second:
        for (String arg : args) {
            continue first; // error: NJS0001
        }
    }
}
