import java.util.Comparator;

public class SuperObjectAsObject {
    static String over(Object o) {
        return "Object";
    }

    static String over(Comparator<Object> c) {
        return "Comparator<Object>";
    }

    static void test(Comparator<? super Object> c) {
        System.out.println(over(c));
    }

    public static void main(String[] args) {
        test(null);
    }
}
