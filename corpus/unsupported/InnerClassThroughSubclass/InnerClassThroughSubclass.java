import around.Around;

public class InnerClassThroughSubclass {
    public static void main(String[] args) {
        Around.OfText.In<Integer> in = null; // error: NJS1001
    }
}
