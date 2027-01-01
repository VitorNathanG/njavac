import unrelated.Near;

public class UnrelatedArrayBounds {
    public static void main(String[] args) {
        System.out.println(Near.numbers().get() == null); // error: NJS0001
    }
}
