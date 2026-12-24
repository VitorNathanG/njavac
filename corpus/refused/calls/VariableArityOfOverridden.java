public class VariableArityOfOverridden {
    static class Base {
        void m(int... all) {
        }
    }

    static class Derived extends Base {
        void m(int[] all) {
        }
    }

    static void call(Derived derived) {
        derived.m(1, 2); // error: NJS0001
    }
}
