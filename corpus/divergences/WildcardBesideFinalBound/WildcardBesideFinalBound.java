import bounds.Whole;

public class WildcardBesideFinalBound {
    public static void main(String[] args) {
        Whole<? extends Runnable> whole = null; // javac: error
        System.out.println(whole);
    }
}
