public class InheritedByEnclosing {
    public static void main(String[] args) {
        System.out.println(d2.Inheriting.Nested.sum() + d2.Inheriting.inLocalClass()
                + d2.Inheriting.inAnonymousClass());
    }
}
