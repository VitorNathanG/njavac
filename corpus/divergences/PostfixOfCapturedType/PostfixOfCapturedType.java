import tally.Tally;

public class PostfixOfCapturedType {
    public static void main(String[] args) {
        System.out.println(Tally.shared.count++); // javac: error
        System.out.println(Tally.shared.count);
    }
}
