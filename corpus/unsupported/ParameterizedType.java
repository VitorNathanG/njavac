public class ParameterizedType {
    static java.util.List<String> list; // error: NJP1001

    public static void main(String[] args) {
        System.out.println(list);
    }
}
