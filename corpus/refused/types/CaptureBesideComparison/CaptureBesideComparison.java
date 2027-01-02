import comparison.Strings;

public class CaptureBesideComparison {
    static boolean isEqual(Number number) {
        // Only the capture of the other argument could make `String` a subtype of `Number`.
        return Strings.second(Strings.ofText().num, number == "x"); // error: NJS0001
    }
}
