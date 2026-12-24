public class InnerClassNotInherited {
    final String name;

    InnerClassNotInherited(String name) {
        this.name = name;
    }

    private class Inner {
        String outer() {
            return name;
        }
    }

    class Heir extends InnerClassNotInherited {
        Heir() {
            super("heir");
        }

        String created() {
            return new Inner().outer();
        }
    }

    public static void main(String[] args) {
        System.out.println(new InnerClassNotInherited("outer").new Heir().created());
    }
}
