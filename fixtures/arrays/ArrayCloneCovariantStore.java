public class ArrayCloneCovariantStore {
    public static void main(String[] args) {
        Object[] oa = new String[1];
        Object[] cl = oa.clone();
        System.out.println(cl != oa);
        cl[0] = new int[0];
    }
}
