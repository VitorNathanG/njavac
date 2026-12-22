public class ArrayStoreCompoundConcat {
    public static void main(String[] args) {
        (true ? new int[1][1] : new String[]{"hi"})[0] += "x";
    }
}
