package tally;

public class Tally<T extends Integer> {
    public T count;

    private Tally(T count) {
        this.count = count;
    }

    public static Tally<? super Integer> shared = new Tally<Integer>(5);
}
