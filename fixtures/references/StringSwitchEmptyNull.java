public class StringSwitchEmptyNull {
    static String sideEffectNull() {
        System.out.println("selector-ran");
        return null;
    }

    public static void main(String[] args) {
        switch (sideEffectNull()) {}
    }
}
