public class InnerClassInitialization {
    static InnerClassInitialization outer(boolean exists) {
        System.out.println("qualifier");
        return exists ? new InnerClassInitialization() : null;
    }

    class First {
        static {
            System.out.println("first initialized");
        }
    }

    class Second {
        static {
            System.out.println("second initialized");
        }
    }

    class Third {
        static {
            System.out.println("third initialized");
        }
    }

    public static void main(String[] args) {
        outer(true).new First();
        try {
            outer(false).new Second();
        } catch (NullPointerException e) {
            System.out.println("no second");
        }
        outer(true).new Third() { };
    }
}
