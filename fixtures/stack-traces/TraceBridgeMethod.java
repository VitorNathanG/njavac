class TraceBridgeMethod {
    Object divide(int by) {
        return null;
    }

    public static void main(String[] args) {
        TraceBridgeMethod target = new TraceBridgeTarget();
        System.out.println(target.divide(1));
        target
            .divide(0);
    }
}

class TraceBridgeTarget
    extends TraceBridgeMethod {

    String divide(int by) {
        return "divided " +
            1 / by;
    }
}
