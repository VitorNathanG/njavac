import tally.Small;

public class NarrowedConstantOfCapturedType {
    public static void main(String[] args) {
        Short one = 1;
        Small.shared.count = one;
        Small.shared.count = 1; // error: NJS0001
    }
}
