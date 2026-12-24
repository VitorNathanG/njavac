public class InheritedOuterField {
    static class Base {
        InheritedOuterField this$0;
    }

    class Inner extends Base { // javac: error
        boolean separate() {
            return this$0 == null && InheritedOuterField.this != null;
        }
    }

    public static void main(String[] args) {
        System.out.println(new InheritedOuterField().new Inner().separate());
    }
}
