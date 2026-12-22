public class ObjectConstructorRecursion {
    static int depth;
    ObjectConstructorRecursion next = depth++ < 3 ? new ObjectConstructorRecursion() : null;
    int[] fail = new int[-depth];

    public static void main(String[] args) {
        System.out.println("start");
        new ObjectConstructorRecursion();
    }
}
