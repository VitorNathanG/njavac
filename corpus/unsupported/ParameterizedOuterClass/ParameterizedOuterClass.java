import nested.Outer;

public class ParameterizedOuterClass {
    public static void main(String[] args) {
        Outer<String>.In<Integer> in = null; // error: NJP1001
    }
}
