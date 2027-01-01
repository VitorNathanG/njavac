public class CompareClassWithSuperclass {
    static boolean isNumber(Integer value) {
        return value.getClass() == Number.class; // javac: error
    }

    public static void main(String[] args) {
        System.out.println(isNumber(1));
    }
}
