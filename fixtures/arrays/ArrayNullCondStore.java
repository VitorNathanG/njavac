public class ArrayNullCondStore {
    public static void main(String[] args) {
        int[] a = {1};
        (true ? null : a)[0] = 1;
    }
}
