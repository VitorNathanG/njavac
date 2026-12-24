class ProtectedOfEnclosingInstance extends l.Base {
    class Inner extends Hiding {
        int outerValue() {
            return value; // error: NJS1001
        }
    }

    public static void main(String[] args) {
        System.out.println(new ProtectedOfEnclosingInstance().new Inner().outerValue());
    }
}

class Hiding extends l.Base {
    private int value = 2;
}
