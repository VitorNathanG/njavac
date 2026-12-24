interface AssertingFace {
    int VALUE = AssertInInterface.log("interface");

    default void run() {
        System.out.println("run");
        assert AssertInInterface.log("assert") == 1; // error: NJS1001
        System.out.println("end");
    }
}

class AssertingSuper {
    static {
        new AssertingSub().run();
    }
}

class AssertingSub extends AssertingSuper implements AssertingFace {
}

public class AssertInInterface {
    static int log(String text) {
        System.out.println(text);
        return 1;
    }

    public static void main(String[] args) {
        new AssertingSub();
    }
}
