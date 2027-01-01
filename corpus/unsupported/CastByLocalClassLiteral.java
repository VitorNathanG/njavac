public class CastByLocalClassLiteral {
    public static void main(String[] args) {
        class Local {
        }
        Object value = new Local();
        Local local = Local.class.cast(value); // error: NJS1001
        System.out.println(local == value);
    }
}
