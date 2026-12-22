public class ArrayNullCondPrimitiveRead {
    public static void main(String[] args) {
        int[] a = {1};
        int x = (true ? null : a)[0];
    }
}
