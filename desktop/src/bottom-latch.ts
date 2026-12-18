export class BottomLatch {
  private revision: string | undefined;
  private armed = false;
  private fired = false;

  update(revision: string, bottom: boolean, downward: boolean, allowed: boolean): boolean {
    if (this.revision !== revision) {
      this.revision = revision;
      this.armed = false;
      this.fired = false;
    }
    if (!allowed) {
      this.armed = false;
      return false;
    }
    if (downward) {
      this.armed = true;
    }
    if (bottom && this.armed && !this.fired) {
      this.fired = true;
      this.armed = false;
      return true;
    }
    return false;
  }
}
