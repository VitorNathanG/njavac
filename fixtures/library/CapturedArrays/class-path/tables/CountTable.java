package tables;

public class CountTable<T extends Integer> {
    public static CountTable<? super Integer> shared =
            new CountTable<Integer>(new Integer[] {5, 6});

    public T[] counts;

    private CountTable(T[] counts) {
        this.counts = counts;
    }
}
