public class QualifierParameterType {
    static class Outer {
        String name = "outer";

        class Inner {
            String text() {
                return "inner of " + name;
            }
        }
    }

    static class Heir extends Outer {
        String own() {
            return this.new Inner() {
                String text() {
                    return super.text() + " in " + name;
                }
            }.text();
        }
    }

    public static void main(String[] args) throws ClassNotFoundException {
        System.out.println(new Heir().own());
        System.out.println(new Heir().new Inner() { }.text());
        Class type = Class.forName("QualifierParameterType$1");
        System.out.println(type.getDeclaredConstructors()[0]);
    }
}
