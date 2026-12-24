public class StaticOfQualifiedSuper extends l.Inheriting {
    class Inner {
        int sum() {
            return StaticOfQualifiedSuper.super.count + StaticOfQualifiedSuper.super.next();
        }
    }

    public static void main(String[] args) {
        System.out.println(new StaticOfQualifiedSuper().new Inner().sum());
    }
}
