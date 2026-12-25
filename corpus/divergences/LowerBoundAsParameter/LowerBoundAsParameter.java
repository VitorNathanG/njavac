import capture.Chooser;

public class LowerBoundAsParameter {
    public static void main(String[] args) {
        Integer five = 5;
        System.out.println(Chooser.of().pick(five)); // javac: error
    }
}
