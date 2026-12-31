import held.Items;

public class CloneOfCapturedArray {
    public static void main(String[] args) {
        int[] copy = Items.integers().get().clone(); // javac: error
        copy[0] = 6;
        System.out.println(copy[0] + copy[1]);
        System.out.println(Items.integers().get().clone().length);
        System.out.println(Items.integers().get().clone()[1]);
    }
}
