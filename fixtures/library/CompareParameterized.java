public class CompareParameterized {
    public static void main(String[] args) {
        // Both operands have the type `Map<String, String>`.
        System.out.println(System.getenv() == System.getenv());
        System.out.println(System.getenv().keySet() != System.getenv().values());
    }
}
