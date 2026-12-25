public class CloneOfIntersection {
    interface Copied {
        Object clone();
    }

    static class Base {
    }

    static class Left extends Base implements Copied {
        public Object clone() {
            return "left";
        }
    }

    static class Right extends Base implements Copied {
        public Object clone() {
            return "right";
        }
    }

    public static void main(String[] args) {
        Object copy = (args.length == 0 ? new Left() : new Right()).clone(); // error: NJS0001
        System.out.println(copy);
    }
}
