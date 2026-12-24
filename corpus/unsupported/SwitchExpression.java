public class SwitchExpression {
    public static void main(String[] args) {
        int x = switch (args.length) { default -> 1; }; // error: NJP1001
    }
}
