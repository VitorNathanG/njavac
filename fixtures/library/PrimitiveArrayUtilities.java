import java.util.Arrays;

public class PrimitiveArrayUtilities {
    static final long[] LONGS = {3, 1, 2};

    int[] ints = {4, 5, 6};
    int size = 2;

    int[] grown() {
        ints = Arrays.copyOf(ints, ints.length * 2);
        ints[size + 1] = 7;
        return ints;
    }

    public static void main(String[] args) {
        PrimitiveArrayUtilities own = new PrimitiveArrayUtilities();
        System.out.println(Arrays.toString(own.grown()));
        System.out.println(Arrays.toString(Arrays.copyOfRange(own.ints, 1, own.size + 2)));
        char[] text = "abc".toCharArray();
        System.out.println(Arrays.toString(Arrays.copyOf(text, 2)));
        System.out.println(Arrays.stream(own.ints).sum());
        System.out.println(Arrays.stream(LONGS, 1, 3).sum());
        System.out.println(Arrays.compare(LONGS, new long[] {3, 1}));
        int[][] grid = {{1, 2}, {3}};
        System.out.println(Arrays.copyOf(grid[0], grid.length + 1).length);
    }
}
