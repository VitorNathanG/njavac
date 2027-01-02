import bounds.Amount;

public class LowerBoundOfVariable {
    public static void main(String[] args) {
        Amount<? super Runnable> amount = null; // javac: error
        System.out.println(amount);
    }
}
