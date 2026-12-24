public class ProtectedOfHidingClass extends l.Base {
    static class Hiding extends l.Base {
        private int value = 2;
    }

    class Between extends Hiding {
        class Inner {
            int read() {
                return value;
            }
        }
    }

    public static void main(String[] args) {
        System.out.println(new ProtectedOfHidingClass().new Between().new Inner().read());
    }
}
