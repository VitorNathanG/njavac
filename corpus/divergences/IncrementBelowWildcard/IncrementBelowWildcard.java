import tally.Tray;

public class IncrementBelowWildcard {
    public static void main(String[] args) {
        int count = Tray.shared.count;
        ++Tray.shared.count; // error: NJS0001
    }
}
