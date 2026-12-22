public class ArrayStoreCovariant {
    public static void main(String[] args) {
        Object[] oa = new String[1];
        Object v = new int[0];
        oa[0] = v;
    }
}
