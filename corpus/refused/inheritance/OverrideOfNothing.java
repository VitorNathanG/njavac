public class OverrideOfNothing {
    @Override // error: NJS0001
    public boolean equals(OverrideOfNothing other) {
        return true;
    }
}
